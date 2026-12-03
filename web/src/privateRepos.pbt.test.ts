import { AsyncLocalStorage } from "node:async_hooks";
import fc from "fast-check";
import { isHttpError, isRedirect, type RequestEvent } from "@sveltejs/kit";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { knobs } from "#lib/testing/pbt.ts";
import { startFeaturePreviews } from "#lib/server/featurePreviews.ts";
import type { WebConfig } from "#lib/server/config.ts";

// a private repo must answer anyone without access exactly like a repo that doesn't
// exist. each case runs one history twice, with alice's secret private and with nothing
// by that name, and compares what every stranger got
vi.mock("#lib/components/timeline/TimelineView.svelte", () => ({ default: () => null }));

const requests = vi.hoisted(() => ({ store: undefined as unknown }));
vi.mock("$app/server", () => ({
	getRequestEvent: () => {
		const event = (requests.store as AsyncLocalStorage<unknown>).getStore();
		if (!event) throw new Error("not in a request");
		return event;
	}
}));

vi.mock("$app/env/private", async (importOriginal) => ({
	...(await importOriginal<typeof import("$app/env/private")>()),
	FEATURE_PREVIEWS: '{"private-repos":["*"]}'
}));

const env = vi.hoisted(() => ({ values: {} as Record<string, string> }));
vi.mock("#lib/server/config.ts", async (importOriginal) => {
	const real = await importOriginal<typeof import("#lib/server/config.ts")>();
	const getConfig = () => real.resolveConfig(env.values);
	// real.getPublicConfig closes over the unmocked getConfig inside config.ts
	const getPublicConfig = () =>
		Object.fromEntries(
			Object.keys(real.getPublicConfig()).map((key) => [
				key,
				getConfig()[key as keyof WebConfig]
			])
		);
	return { ...real, getConfig, getPublicConfig };
});

const { handle, handleError, handleFetch } = await import("./hooks.server");
const { lookups } = await import("#lib/api/lookupCache.ts");

const events = new AsyncLocalStorage<RequestEvent>();
requests.store = events;

const ORIGIN = "https://tangled.test";
const KNOT = "knot.test";
const MIRROR = "https://mirror.test";
const ARCHIVE_PATH = "/xrpc/org.tangled.temp.git.getArchive";
const archiveToken = (repo: string, ref: string) => `signed-${repo}-${ref}`;

interface User {
	did: string;
	handle: string;
}
const alice: User = { did: "did:plc:alice", handle: "alice.test" };
const carol: User = { did: "did:plc:carol", handle: "carol.test" };
const bob: User = { did: "did:plc:bob", handle: "bob.test" };
const USERS = [alice, carol, bob];

interface Repo {
	did: string;
	name: string;
	private: boolean;
	members: string[];
}

type Secret = "private" | "missing";

const worldRepos = (secret: Secret): Repo[] => [
	{ did: "did:plc:openrepo", name: "open", private: false, members: [alice.did] },
	...(secret === "missing"
		? []
		: [
				{
					did: "did:plc:secretrepo",
					name: "secret",
					private: true,
					members: [alice.did, carol.did]
				}
			])
];

const NOW = Date.parse("2026-11-20T12:00:00Z");
const token = (sub: string, exp = NOW / 1000 + 3600) =>
	[{ alg: "ES256K" }, { sub, iat: NOW / 1000 - 60, exp }]
		.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
		.concat("sig")
		.join(".");
const forged = (sub: string) => token(sub).replace(/sig$/, "forged");
const expired = (sub: string) => token(sub, NOW / 1000 - 1);

// a compliant bobbin: a non-member gets the answer for a repo that doesn't exist
const createBobbin = (repos: Repo[], anonymousCaching: string | undefined) => {
	const viewerOf = (request: Request): string | undefined => {
		if (request.headers.has("authorization")) return undefined;
		const header = request.headers.get("x-tangled-viewer");
		if (!header) return undefined;
		const [, payload, sig] = header.split(".");
		if (sig !== "sig") return undefined;
		const claims = JSON.parse(Buffer.from(payload, "base64url").toString()) as {
			sub: string;
			exp: number;
		};
		return claims.exp * 1000 > NOW ? claims.sub : undefined;
	};

	const visible = (viewer: string | undefined) =>
		repos.filter(
			(repo) => !repo.private || (viewer !== undefined && repo.members.includes(viewer))
		);

	const view = (repo: Repo) => ({
		uri: `at://${repo.did}/org.tangled.repo.manifest/self`,
		cid: "bafyreib2rxk3rh6kzwq",
		value: {
			$type: "org.tangled.repo.manifest",
			declaration: { owner: alice.did, name: repo.name },
			...(repo.private ? { visibility: "private" } : {}),
			description: `${repo.name} description`,
			spindle: "spindle.test",
			createdAt: "2026-10-01T00:00:00.000Z"
		},
		knot: KNOT,
		git: { defaultBranch: "main", isEmpty: false }
	});

	const basic = (repo: Repo) => ({
		did: repo.did,
		uri: view(repo).uri,
		slug: repo.name,
		owner: { did: alice.did, handle: alice.handle },
		description: `${repo.name} description`,
		createdAt: "2026-10-01T00:00:00.000Z",
		private: repo.private,
		syncing: false,
		starCount: 0,
		forkCount: 0,
		openIssueCount: 0,
		openPullCount: 0
	});

	const doc = (user: User) => ({
		did: user.did,
		handle: user.handle,
		pds: "https://pds.test",
		signing_key: "zQ3sh"
	});

	type Answer = { status: number; body: unknown; served: Repo[] };
	const notFound = (): Answer => ({
		status: 404,
		body: { error: "RecordNotFound", message: "not found" },
		served: []
	});
	const found = (body: unknown, served: Repo[] = []): Answer => ({ status: 200, body, served });

	const query = (nsid: string, params: URLSearchParams, viewer: string | undefined): Answer => {
		const seen = visible(viewer);
		const byDid = (did: string | null) => seen.find((repo) => repo.did === did);
		const repoOf = (key: string) => byDid(params.get(key));
		const ticketRepo = (uri: string | null) => byDid(uri?.split("/")[2] ?? null);
		const forRepo = (repo: Repo | undefined, body: unknown) =>
			repo ? found(body, [repo]) : notFound();
		const ref = (name: string) => ({ ...COMMIT, name, totalCommits: 1 });
		const file = { name: "README.md", mode: "100644", size: FILE.length };
		switch (nsid) {
			case "org.tangled.temp.repo.getRepoView": {
				const owner = params.get("owner")?.toLowerCase();
				const name = params.get("name")?.toLowerCase();
				const repo = seen.find(
					(repo) => repo.name === name && (owner === alice.did || owner === alice.handle)
				);
				if (!repo) return notFound();
				if (params.get("canonicalOnly") === "true" && owner !== alice.handle) {
					return found({ redirect: alice.handle }, [repo]);
				}
				const requested = params.get("viewer");
				return found(
					{
						owner: doc(alice),
						repo: view(repo),
						counts: { stars: 0, issues: 0, pulls: 0, forks: 0 },
						public: !repo.private,
						complete: true,
						viewer:
							requested && (!repo.private || requested === viewer)
								? { role: requested === alice.did ? "owner" : "collaborator" }
								: undefined
					},
					[repo]
				);
			}
			case "org.tangled.temp.identity.resolveActor": {
				const identifier = params.get("identifier")?.toLowerCase();
				const name = params.get("name")?.toLowerCase();
				const knownRepo = repos.find((repo) => repo.did === identifier);
				if (knownRepo) {
					return !name && seen.includes(knownRepo)
						? found({ actor: doc(alice), repo: view(knownRepo) }, [knownRepo])
						: notFound();
				}
				const actor = USERS.find(
					(user) => user.did === identifier || user.handle === identifier
				);
				if (!actor) return notFound();
				if (!name) return found({ actor: doc(actor) });
				const repo = seen.find((repo) => repo.name === name && actor.did === alice.did);
				return repo ? found({ actor: doc(actor), repo: view(repo) }, [repo]) : notFound();
			}
			case "blue.microcosm.identity.resolveMiniDoc": {
				const id = (params.get("identifier") ?? "").toLowerCase();
				const user = USERS.find((u) => u.did === id || u.handle === id);
				if (repos.some((repo) => repo.did === id)) {
					return found({ did: id, handle: "handle.invalid", pds: `https://${KNOT}` });
				}
				return user
					? found(doc(user))
					: {
							status: 400,
							body: { error: "InvalidRequest", message: "unresolved" },
							served: []
						};
			}
			case "org.tangled.temp.repo.getRepoByName":
			case "org.tangled.repo.getRepoByName": {
				const owner = params.get("owner");
				const name = (params.get("name") ?? "").toLowerCase();
				const repo = seen.find((r) => owner === alice.did && r.name === name);
				return repo ? found(view(repo), [repo]) : notFound();
			}
			case "org.tangled.repo.getRepoByRepoDid":
			case "org.tangled.repo.getRepo": {
				const repo = byDid(params.get("repoDid") ?? params.get("repo"));
				return repo ? found(view(repo), [repo]) : notFound();
			}
			case "org.tangled.repo.getReposByRepoDids": {
				const items = params.getAll("dids").flatMap((did) => {
					const repo = byDid(did);
					return repo ? [repo] : [];
				});
				return found({ items: items.map(view) }, items);
			}
			case "org.tangled.repo.listRepos": {
				const owned = params.get("subject") === alice.did ? seen : [];
				return found({ items: owned.map(view) }, owned);
			}
			case "org.tangled.search.query": {
				const q = (params.get("q") ?? "").toLowerCase();
				const hits = seen.filter((repo) =>
					q.split(/\s+/).some((word) => repo.name.includes(word))
				);
				return found(
					{ hits: hits.map((repo) => ({ uri: view(repo).uri })), total: hits.length },
					hits
				);
			}
			case "org.tangled.feed.getTimeline":
				return found(
					{
						feed: seen.map((repo) => ({
							createdAt: "2026-10-01T00:00:00.000Z",
							event: {
								$type: "org.tangled.feed.getTimeline#repoEvent",
								repo: basic(repo)
							}
						}))
					},
					seen
				);
			case "org.tangled.track.getTicketView": {
				const uri = params.get("uri");
				const repo = ticketRepo(uri);
				if (!repo) return notFound();
				const pull = uri?.endsWith("/3kpull");
				return found(
					{
						uri,
						cid: CID,
						repo: { did: repo.did },
						author: doc(alice),
						title: { text: pull ? "fixture pull title" : "fixture issue title" },
						state: "open",
						createdAt: WHEN,
						targetBranch: pull ? "main" : undefined
					},
					[repo]
				);
			}
			case "org.tangled.temp.review.listPatches": {
				const repo = ticketRepo(params.get("ticket"));
				if (!repo) return notFound();
				return found(
					{
						items: [
							{
								uri: `at://${repo.did}/org.tangled.review.patch/3kpatch`,
								value: { base: { oid: BASE }, head: { oid: SHA }, createdAt: WHEN }
							}
						]
					},
					[repo]
				);
			}
			case "org.tangled.repo.listArtifacts": {
				const repo = repoOf("subject");
				if (!repo) return notFound();
				return found(
					{
						items: [
							{
								uri: `at://${repo.did}/org.tangled.repo.artifact/3kart`,
								cid: CID,
								value: {
									$type: "org.tangled.repo.artifact",
									name: "a.tgz",
									createdAt: WHEN,
									subject: { $type: "org.tangled.git.oid", oid: SHA },
									artifact: {
										$type: "blob",
										ref: { $link: CID },
										mimeType: "application/gzip",
										size: ARTIFACT.length
									}
								}
							}
						]
					},
					[repo]
				);
			}
			case "org.tangled.temp.git.listCommitsByRef":
				return forRepo(repoOf("repo"), { commits: [COMMIT] });
			case "org.tangled.temp.git.getRef":
				return forRepo(
					repoOf("repo"),
					ref(params.get("ref") === "v1" ? "refs/tags/v1" : "refs/heads/main")
				);
			case "org.tangled.temp.git.getTree":
				return forRepo(repoOf("repo"), { entries: [file] });
			case "org.tangled.temp.git.getEntry":
				return forRepo(repoOf("repo"), file);
			case "org.tangled.temp.git.getBlob":
				return forRepo(repoOf("repo"), FILE);
			case "org.tangled.temp.git.formatPatch":
				return forRepo(repoOf("repo"), PATCH);
			case "org.tangled.actor.getProfileActivity":
				return found({ months: [], truncated: false });
			case "org.tangled.actor.getTrending":
				return found({ repos: seen.map(basic) }, seen);
			default: {
				const named = [...params.values()].flatMap((value) => {
					const repo = byDid(value);
					return repo ? [repo] : [];
				});
				return found(
					{ items: [], hits: [], commits: [], tags: [], branches: [], total: 0 },
					named
				);
			}
		}
	};

	const refsIn = (value: unknown, refs: Set<string>) => {
		if (typeof value === "string" && /^(did:|at:\/\/)/.test(value)) refs.add(value);
		else if (Array.isArray(value)) for (const item of value) refsIn(item, refs);
		else if (value && typeof value === "object")
			for (const item of Object.values(value)) refsIn(item, refs);
		return refs;
	};

	const enrich = (
		body: {
			xrpc: string;
			params?: Record<string, unknown>;
			enrich: { source: string; type: string }[];
		},
		viewer: string | undefined
	): Answer => {
		const params = new URLSearchParams();
		for (const [key, value] of Object.entries(body.params ?? {}))
			for (const item of [value].flat()) params.append(key, String(item));
		const inner = query(body.xrpc, params, viewer);
		if (inner.status !== 200) return inner;
		const seen = visible(viewer);
		const data: Record<string, Record<string, Record<string, unknown>>> = {};
		const served = [...inner.served];
		for (const ref of refsIn(inner.body, new Set())) {
			const did = ref.startsWith("at://") ? ref.slice(5).split("/")[0] : ref;
			const user = USERS.find((u) => u.did === did);
			const repo = seen.find((r) => r.did === did);
			if (repo) served.push(repo);
			for (const { source, type } of body.enrich) {
				const payload =
					type === "blue.microcosm.identity.resolveMiniDoc"
						? user && doc(user)
						: type === "org.tangled.repo.defs#repoViewBasic"
							? repo && basic(repo)
							: type === "org.tangled.query.enrichResponse#count"
								? 0
								: undefined;
				if (payload === undefined) continue;
				((data[ref] ??= {})[source] ??= {})[type] = payload;
			}
		}
		return { status: 200, body: { output: inner.body, data }, served };
	};

	return async (request: Request): Promise<Response> => {
		const url = new URL(request.url);
		const nsid = url.pathname.replace(/^\/xrpc\//, "");
		const viewer = viewerOf(request);
		if (url.pathname === ARCHIVE_PATH) {
			const repo = visible(viewer).find((repo) => repo.did === url.searchParams.get("repo"));
			const ref = url.searchParams.get("ref");
			if (!repo?.private || !ref) return new Response(null, { status: 404 });
			expect(request.redirect).toBe("manual");
			expect(request.cache).toBe("no-store");
			const location = new URL(`${ARCHIVE_PATH}${url.search}`, MIRROR);
			location.searchParams.set("token", archiveToken(repo.did, ref));
			return new Response(null, {
				status: 302,
				headers: { location: location.href, "cache-control": "no-store" }
			});
		}
		const answer =
			request.method === "POST" && nsid === "org.tangled.query.enrichResponse"
				? enrich(await request.json(), viewer)
				: query(nsid, url.searchParams, request.method === "GET" ? viewer : undefined);
		const raw = typeof answer.body === "string";
		const headers = new Headers({ "content-type": raw ? "text/plain" : "application/json" });
		if (answer.served.some((repo) => repo.private)) headers.set("cache-control", "no-store");
		else if (viewer && nsid === "org.tangled.query.enrichResponse")
			headers.set("cache-control", "no-store");
		else if (viewer) headers.set("cache-control", "private");
		else if (anonymousCaching) headers.set("cache-control", anonymousCaching);
		return new Response(raw ? String(answer.body) : JSON.stringify(answer.body), {
			status: answer.status,
			headers
		});
	};
};

// non-bobbin upstreams get no member auth from web and answer 400 on private repos
// knots and spindles only ever see the server, which never holds a member's credentials
const createElsewhere = (repos: Repo[]) => async (request: Request) => {
	const url = new URL(request.url);
	if (url.origin === MIRROR && url.pathname === ARCHIVE_PATH) {
		const repo = repos.find((repo) => repo.did === url.searchParams.get("repo"));
		if (
			!repo?.private ||
			url.searchParams.get("ref") !== SHA ||
			url.searchParams.get("token") !== archiveToken(repo.did, SHA)
		)
			return new Response(null, { status: 404 });
		return new Response(ARCHIVE_BYTES, { headers: { "cache-control": "no-store" } });
	}
	const names = [url.searchParams.get("did"), url.searchParams.get("repo")];
	const open = repos.some(
		(repo) => !repo.private && (names.includes(repo.did) || url.pathname.includes(repo.did))
	);
	if (open && url.pathname === "/xrpc/com.atproto.sync.getBlob") return new Response(ARTIFACT);
	if (open && url.pathname === "/xrpc/org.tangled.ci.queryPipelines")
		return Response.json({
			pipelines: [
				{
					id: "3kpipe",
					repo: "did:plc:openrepo",
					commit: SHA,
					trigger: { $type: "org.tangled.ci.trigger.manual" },
					workflows: [{ id: "build", name: "build", status: "success" }]
				}
			],
			total: 1
		});
	return open
		? Response.json({ items: [], pipelines: [] })
		: Response.json({ error: "RepoNotFound", message: "not found" }, { status: 400 });
};

interface Visitor {
	name: string;
	member: boolean;
	cookies: Record<string, string>;
	headers?: Record<string, string>;
}

const signedIn = (user: User, viewer = token(user.did)) => ({
	"__Host-tangled.viewer": viewer,
	"__Host-tangled.currentDid": user.did,
	"__Host-tangled.currentHandle": user.handle
});

const VISITORS: Visitor[] = [
	{ name: "owner", member: true, cookies: signedIn(alice) },
	{ name: "collaborator", member: true, cookies: signedIn(carol) },
	{ name: "signed out", member: false, cookies: {} },
	{ name: "stranger", member: false, cookies: signedIn(bob) },
	{
		name: "stranger still holding the owner's viewer cookie",
		member: false,
		cookies: { ...signedIn(bob), "__Host-tangled.viewer": token(alice.did) }
	},
	{
		name: "signed out with the owner's viewer cookie left behind",
		member: false,
		cookies: { "__Host-tangled.viewer": token(alice.did) }
	},
	{
		name: "stranger sending the owner's token as the viewer header",
		member: false,
		cookies: signedIn(bob),
		headers: { "x-tangled-viewer": token(alice.did) }
	},
	{
		name: "owner signed in with a sibling subdomain's viewer cookie",
		member: false,
		cookies: { "tangled.viewer": token(alice.did), "__Host-tangled.currentDid": alice.did }
	},
	{
		name: "owner whose viewer token expired",
		member: false,
		cookies: signedIn(alice, expired(alice.did))
	},
	{
		name: "owner holding a viewer token bobbin never signed",
		member: false,
		cookies: signedIn(alice, forged(alice.did))
	}
];

const SHA = "0123456789abcdef0123456789abcdef01234567";
const BASE = "1".repeat(40);
const CID = "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4";
const WHEN = "2026-10-02T00:00:00.000Z";
const AUTHOR = { name: "alice", email: alice.did, when: WHEN };
const COMMIT = {
	oid: SHA,
	parents: [BASE],
	extraHeaders: [],
	message: "fixture commit",
	author: AUTHOR,
	committer: AUTHOR,
	when: WHEN
};
const PATCH = "diff --git a/README.md b/README.md\n+fixture file contents\n";
const FILE = "fixture file contents";
const ARTIFACT = "fixture artifact bytes";
const ARCHIVE_BYTES = Uint8Array.of(31, 139, 8, 0, 42);

interface Probe {
	id: string;
	kind: "page" | "endpoint";
	method?: string;
	path: (owner: string, name: string) => string;
	params: (owner: string, name: string) => Record<string, string>;
}

const repoPage = (id: string, rest = "", extra: Record<string, string> = {}): Probe => ({
	id: `/[handle]/[repo]${id}`,
	kind: "page",
	path: (owner, name) => `/${owner}/${name}${rest}`,
	params: (owner, name) => ({ handle: owner, repo: name, ...extra })
});

const repoEndpoint = (
	id: string,
	rest: string,
	extra: Record<string, string> = {},
	method = "GET"
): Probe => ({ ...repoPage(id, rest, extra), kind: "endpoint", method });

const PROBES: Probe[] = [
	repoPage(""),
	repoPage("/issues", "/issues"),
	repoPage("/issues/[rkey]", "/issues/3kissue", { rkey: "3kissue" }),
	repoPage("/issues/new", "/issues/new"),
	repoPage("/pulls", "/pulls"),
	repoPage("/pulls/[rkey]", "/pulls/3kpull", { rkey: "3kpull" }),
	repoPage("/pulls/[rkey]/[version]/[[range]]", "/pulls/3kpull/0", {
		rkey: "3kpull",
		version: "0",
		range: ""
	}),
	repoPage("/pulls/new", "/pulls/new"),
	repoPage("/tree/[ref]", "/tree/main", { ref: "main" }),
	repoPage("/tree/[ref]/[...path]", "/tree/main/src", { ref: "main", path: "src" }),
	repoPage("/blob/[ref]/[...path]", "/blob/main/README.md", { ref: "main", path: "README.md" }),
	repoPage("/commit/[ref]", `/commit/${SHA}`, { ref: SHA }),
	repoPage("/commits/[ref]", "/commits/main", { ref: "main" }),
	repoPage("/compare/[...spec]", "/compare/main...dev", { spec: "main...dev" }),
	repoPage("/history/[ref]/[...path]", "/history/main/README.md", {
		ref: "main",
		path: "README.md"
	}),
	repoPage("/branches", "/branches"),
	repoPage("/tags", "/tags"),
	repoPage("/tags/[tag]", "/tags/v1", { tag: "v1" }),
	repoPage("/forks", "/forks"),
	repoPage("/stars", "/stars"),
	repoPage("/languages", "/languages"),
	repoPage("/pipelines", "/pipelines"),
	repoPage("/pipelines/[pipeline]/workflow/[workflow]", "/pipelines/3kpipe/workflow/build", {
		pipeline: "3kpipe",
		workflow: "build"
	}),
	repoPage("/search", "/search?q=kelp"),
	repoPage("/settings", "/settings"),
	repoPage("/settings/access", "/settings/access"),
	repoPage("/settings/rename", "/settings/rename"),
	repoPage("/settings/access/new", "/settings/access/new"),
	repoPage("/settings/hooks", "/settings/hooks"),
	repoPage("/settings/labels/new", "/settings/labels/new"),
	repoPage("/settings/sites", "/settings/sites"),
	repoPage("/fork", "/fork"),
	repoEndpoint("/raw/[ref]/[...path]", "/raw/main/README.md", { ref: "main", path: "README.md" }),
	repoEndpoint("/archive/[...ref]", `/archive/${SHA}.tar.gz?prefix=src`, {
		ref: `${SHA}.tar.gz`
	}),
	repoEndpoint("/artifacts/[rkey]", "/artifacts/3kart", { rkey: "3kart" }),
	repoEndpoint("/tags/[tag]/download/[file]", "/tags/v1/download/a.tgz", {
		tag: "v1",
		file: "a.tgz"
	}),
	repoEndpoint("/commit-statuses", `/commit-statuses?sha=${SHA}`),
	repoEndpoint("/commit/[spec=rawCommit]", `/commit/${SHA}.patch`, { spec: `${SHA}.patch` }),
	repoEndpoint("/pulls/[rkey]/[version].patch", "/pulls/3kpull/0.patch", {
		rkey: "3kpull",
		version: "0"
	}),
	repoEndpoint("/feed.atom", "/feed.atom"),
	repoEndpoint("/ticket-ref/[rkey]", "/ticket-ref/3kissue", { rkey: "3kissue" }),
	repoEndpoint("/info/refs", "/info/refs?service=git-upload-pack"),
	repoEndpoint("/git-upload-pack", "/git-upload-pack", {}, "POST"),
	repoEndpoint("/git-receive-pack", "/git-receive-pack", {}, "POST"),
	repoEndpoint("/git-upload-archive", "/git-upload-archive", {}, "POST"),
	{
		id: "/[handle]/info/refs",
		kind: "endpoint",
		path: () => "/did:plc:secretrepo/info/refs?service=git-upload-pack",
		params: () => ({ handle: "did:plc:secretrepo" })
	},
	{
		id: "/[handle]",
		kind: "page",
		path: () => "/did:plc:secretrepo",
		params: () => ({ handle: "did:plc:secretrepo" })
	},
	{
		id: "/[handle]/[repo]",
		kind: "page",
		path: () => "/did:plc:secretrepo/issues",
		params: () => ({ handle: "did:plc:secretrepo", repo: "issues" })
	},
	{
		id: "/[handle]",
		kind: "page",
		path: () => "/alice.test?tab=repos",
		params: () => ({ handle: "alice.test" })
	},
	{ id: "/search", kind: "page", path: () => "/search?q=secret", params: () => ({}) },
	{ id: "/timeline", kind: "page", path: () => "/timeline", params: () => ({}) },
	{ id: "/", kind: "page", path: () => "/", params: () => ({}) },
	{ id: "/notifications", kind: "page", path: () => "/notifications", params: () => ({}) }
];

const modules = import.meta.glob<Record<string, unknown>>("./routes/**/+*.ts");
const routeModule = async (dir: string, file: string) => {
	const load = modules[`./routes/${dir ? `${dir}/` : ""}${file}`];
	return load ? await load() : undefined;
};

// [handle]/[repo]/+layout@.svelte resets layouts to root
const layoutDirs = (id: string) => {
	const segments = id.split("/").filter(Boolean);
	const dirs = [""];
	for (let i = 1; i <= segments.length; i++) dirs.push(segments.slice(0, i).join("/"));
	return dirs.includes("[handle]/[repo]") ? dirs.filter((dir) => dir !== "[handle]") : dirs;
};

type Load = (event: unknown) => unknown;
interface Node {
	server?: Record<string, unknown>;
	universal?: Record<string, unknown>;
}

const routeNodes = async (id: string): Promise<Node[]> => {
	const dirs = layoutDirs(id);
	const leaf = dirs.at(-1) ?? "";
	const nodes = await Promise.all([
		...dirs.map(async (dir) => ({
			server: await routeModule(dir, "+layout.server.ts"),
			universal: await routeModule(dir, "+layout.ts")
		})),
		(async () => ({
			server: await routeModule(leaf, "+page.server.ts"),
			universal: await routeModule(leaf, "+page.ts")
		}))()
	]);
	return nodes.filter((node) => node.server || node.universal);
};

const landed = async (value: unknown, depth = 0): Promise<unknown> => {
	if (depth > 12) return "[deep]";
	if (value instanceof Promise)
		return value.then(
			(resolved) => landed(resolved, depth + 1),
			(cause) => ({ rejected: describeError(cause) })
		);
	if (Array.isArray(value)) return Promise.all(value.map((item) => landed(item, depth + 1)));
	if (value instanceof URL || value instanceof Date) return String(value);
	if (typeof value === "function") return "[function]";
	if (value && typeof value === "object") {
		const entries = await Promise.all(
			Object.entries(value).map(async ([key, item]) => [key, await landed(item, depth + 1)])
		);
		return Object.fromEntries(entries);
	}
	return value;
};

const describeError = (cause: unknown) => {
	if (isHttpError(cause)) return { status: cause.status, body: cause.body };
	if (isRedirect(cause)) return { status: cause.status, location: cause.location };
	const handled = handleError({
		error: cause,
		event: events.getStore(),
		status: 500,
		message: "Internal Error",
		kind: "unknown"
	} as unknown as Parameters<typeof handleError>[0]) as { status?: number; message?: string };
	return {
		status: handled?.status ?? 500,
		body: { message: handled?.message ?? "Internal Error" }
	};
};

const thrown = (cause: unknown, setHeaders: Headers): Response => {
	if (isRedirect(cause))
		return new Response(null, {
			status: cause.status,
			headers: { ...Object.fromEntries(setHeaders), location: cause.location }
		});
	const { status, body } = describeError(cause) as { status: number; body: unknown };
	return Response.json(body, { status, headers: setHeaders });
};

// sveltekit returns private, no-store for every __data.json, redirects and errors too
const dataResponse = (body: unknown) =>
	Response.json(body, { headers: { "cache-control": "private, no-store" } });

const dataError = (cause: unknown) =>
	isRedirect(cause)
		? { type: "redirect", location: cause.location }
		: { type: "error", error: describeError(cause) };

const runEndpoint = async (event: RequestEvent, probe: Probe, setHeaders: Headers) => {
	const mod = await routeModule(probe.id.slice(1), "+server.ts");
	const handler = mod?.[probe.method ?? "GET"] as ((event: RequestEvent) => Response) | undefined;
	if (!handler) return new Response(null, { status: 405 });
	try {
		const response = await handler(event);
		const headers = new Headers(response.headers);
		for (const [name, value] of setHeaders) headers.set(name, value);
		return new Response(response.body, { status: response.status, headers });
	} catch (cause) {
		return thrown(cause, setHeaders);
	}
};

const runPage = async (event: RequestEvent, probe: Probe, setHeaders: Headers) => {
	const nodes = await routeNodes(probe.id);
	const ssr = !nodes.some((node) => node.universal?.ssr === false || node.server?.ssr === false);
	// kit skips loads for an ordinary ssr=false html request, but not __data.json
	if (!event.isDataRequest && !ssr) return new Response("<shell>", { headers: setHeaders });
	const helpers = { depends() {}, untrack: <T>(fn: () => T) => fn() };
	const server: unknown[] = [];
	try {
		for (const [index, node] of nodes.entries()) {
			const load = node.server?.load as Load | undefined;
			const parent = async () => Object.assign({}, ...server.slice(0, index));
			server.push(load ? await load({ ...event, ...helpers, parent }) : null);
		}
		if (event.isDataRequest) return dataResponse({ type: "data", nodes: await landed(server) });
		const shown: unknown[] = [];
		for (const [index, node] of nodes.entries()) {
			const load = node.universal?.load as Load | undefined;
			const parent = async () => Object.assign({}, ...shown.slice(0, index));
			shown.push(
				load
					? await load({
							url: event.url,
							params: event.params,
							route: event.route,
							fetch: event.fetch,
							setHeaders: event.setHeaders,
							data: server[index],
							parent,
							...helpers
						})
					: server[index]
			);
		}
		return new Response(JSON.stringify(await landed(Object.assign({}, ...shown))), {
			headers: { ...Object.fromEntries(setHeaders), "content-type": "text/html" }
		});
	} catch (cause) {
		if (event.isDataRequest) return dataResponse(dataError(cause));
		return thrown(cause, setHeaders);
	}
};

const storable = (response: Projection) => {
	const headers = new Map(response.headers);
	const cc = new Map(
		(headers.get("cache-control") ?? "")
			.toLowerCase()
			.split(",")
			.map((part) => part.trim().split("=") as [string, string?])
			.filter(([name]) => name)
			.map(([name, value]) => [name, value ?? ""])
	);
	const lifetime = Number(cc.get("s-maxage") ?? cc.get("max-age") ?? 0);
	return (
		!headers.has("set-cookie") &&
		response.cookies.length === 0 &&
		!["no-store", "private", "no-cache"].some((name) => cc.has(name)) &&
		lifetime > 0 &&
		!headers.get("vary")?.includes("*")
	);
};

// a cdn in front: keeps what a response lets a shared cache keep, keyed by url and vary,
// and cookies don't split it
const createCdn = () => {
	const stored = new Map<string, Projection>();
	const keyOf = (request: Request, vary: string | undefined) =>
		[
			request.url,
			...(vary ?? "")
				.split(",")
				.map((name) => name.trim().toLowerCase())
				.filter(Boolean)
				.map((name) => `${name}=${request.headers.get(name)}`)
		].join(" ");
	const varies = new Map<string, string>();
	return {
		lookup: (request: Request) =>
			request.method === "GET"
				? stored.get(keyOf(request, varies.get(request.url)))
				: undefined,
		offer(request: Request, response: Projection) {
			if (request.method !== "GET" || !storable(response)) return;
			const headers = new Map(response.headers);
			varies.set(request.url, headers.get("vary") ?? "");
			stored.set(keyOf(request, headers.get("vary")), { ...response, calls: [] });
		}
	};
};

interface Projection {
	status: number;
	headers: [string, string][];
	body: string;
	cookies: string[];
	calls: string[];
}

interface Config {
	lookupTtl: number;
	anonymousCaching: string | undefined;
	bobbinUrl: string;
}

const traces = new AsyncLocalStorage<string[]>();

const createWorld = (secret: Secret, config: Config) => {
	const repos = worldRepos(secret);
	const bobbin = createBobbin(repos, config.anonymousCaching);
	const elsewhere = createElsewhere(repos);
	const bobbinOrigin = new URL(config.bobbinUrl).origin;
	const upstream = async (request: Request): Promise<Response> => {
		const body = request.method === "POST" ? await request.clone().text() : "";
		traces
			.getStore()
			?.push(
				`${request.method} ${request.url} ${body} viewer=${request.headers.get("x-tangled-viewer") ?? "-"} cookie=${request.headers.get("cookie") ?? "-"}`
			);
		return new URL(request.url).origin === bobbinOrigin ? bobbin(request) : elsewhere(request);
	};
	return { upstream, cdn: createCdn() };
};
type World = ReturnType<typeof createWorld>;

const cookieHeader = (cookies: Record<string, string>) =>
	Object.entries(cookies)
		.map(([name, value]) => `${name}=${value}`)
		.join("; ");

// kit's fetch hands the browser's cookies to the page's host and its subdomains
const kitFetch = (page: URL, browser: Request, world: World) => async (request: Request) => {
	const url = new URL(request.url);
	if (url.origin === page.origin) return new Response("internal", { status: 404 });
	if (`.${url.hostname}`.endsWith(`.${page.hostname}`) && request.credentials !== "omit") {
		const forwarded = new Request(request);
		forwarded.headers.set("cookie", browser.headers.get("cookie") ?? "");
		return world.upstream(forwarded);
	}
	return world.upstream(request);
};

const serve = async (
	world: World,
	visitor: Visitor,
	probe: Probe,
	name: string,
	data: boolean
): Promise<Projection> => {
	const url = new URL(probe.path(alice.handle, name), ORIGIN);
	const asked =
		data && probe.kind === "page"
			? new URL(`${url.pathname.replace(/\/$/, "")}/__data.json${url.search}`, ORIGIN)
			: url;
	const method = probe.method ?? "GET";
	const request = new Request(asked, {
		method,
		headers: {
			accept: data ? "*/*" : "text/html",
			"user-agent": "git/2.47.0",
			cookie: cookieHeader(visitor.cookies),
			...visitor.headers
		},
		body: method === "POST" ? "0000" : undefined
	});
	const hit = world.cdn.lookup(request);
	if (hit) return hit;

	const cookies: string[] = [];
	const setHeaders = new Headers();
	const event = {
		url,
		request,
		params: probe.params(alice.handle, name),
		route: { id: probe.id },
		locals: {},
		platform: undefined,
		isDataRequest: data && probe.kind === "page",
		isSubRequest: false,
		cookies: {
			get: (cookie: string) => visitor.cookies[cookie],
			getAll: () => Object.entries(visitor.cookies).map(([name, value]) => ({ name, value })),
			set: (cookie: string, value: string) => cookies.push(`${cookie}=${value}`),
			delete: (cookie: string) => cookies.push(`${cookie}=`),
			serialize: () => ""
		},
		getClientAddress: () => "203.0.113.7",
		setHeaders: (headers: Record<string, string>) => {
			for (const [header, value] of Object.entries(headers)) setHeaders.set(header, value);
		},
		fetch: (input: RequestInfo | URL, init?: RequestInit) =>
			handleFetch({
				event,
				request:
					input instanceof Request
						? input
						: new Request(new URL(String(input), url), init),
				fetch: kitFetch(url, request, world)
			} as unknown as Parameters<typeof handleFetch>[0])
	} as unknown as RequestEvent;

	const resolve = async (
		current: RequestEvent,
		options?: Parameters<Parameters<typeof handle>[0]["resolve"]>[1]
	) => {
		const response =
			probe.kind === "endpoint"
				? await runEndpoint(current, probe, setHeaders)
				: await runPage(current, probe, setHeaders);
		if (!response.headers.get("content-type")?.includes("text/html")) return response;
		const html = await options?.transformPageChunk?.({
			html: await response.text(),
			done: true
		});
		return new Response(html, response);
	};

	const calls: string[] = [];
	let response: Response;
	try {
		response = await traces.run(calls, () =>
			events.run(event, () => handle({ event, resolve } as Parameters<typeof handle>[0]))
		);
	} catch (cause) {
		response = event.isDataRequest
			? dataResponse(dataError(cause))
			: thrown(cause, new Headers());
	}
	const projection: Projection = {
		status: response.status,
		headers: [...response.headers].sort(([a], [b]) => a.localeCompare(b)),
		body: await response.text(),
		cookies,
		calls
	};
	world.cdn.offer(request, projection);
	return projection;
};

interface Step {
	visitor: number;
	probe: number;
	name?: string;
	data: boolean;
	together: boolean;
}

interface Case {
	config: Config;
	name: string;
	probes: number[];
	steps: Step[];
}

const caseArb: fc.Arbitrary<Case> = fc.record({
	config: fc.record({
		lookupTtl: fc.constantFrom(0, 60_000),
		anonymousCaching: fc.constantFrom(undefined, "public, max-age=60"),
		bobbinUrl: fc.constantFrom("https://bobbin.test", "https://api.tangled.test")
	}),
	name: fc.constantFrom("secret", "Secret"),
	probes: fc.uniqueArray(fc.nat(PROBES.length - 1), { minLength: 1, maxLength: 3 }),
	steps: fc.array(
		fc.record(
			{
				visitor: fc.oneof(
					fc.constantFrom(
						...VISITORS.flatMap((visitor, index) => (visitor.member ? [index] : []))
					),
					fc.nat(VISITORS.length - 1)
				),
				probe: fc.nat(2),
				name: fc.constantFrom("open", "SECRET"),
				data: fc.boolean(),
				together: fc.boolean()
			},
			{ requiredKeys: ["visitor", "probe", "data", "together"] }
		),
		{ minLength: 1, maxLength: 10 }
	)
});

const batchesOf = (steps: Step[]) => {
	const batches: Step[][] = [];
	for (const [index, step] of steps.entries())
		batches.push(index > 0 && step.together ? batches[index - 1] : []);
	for (const [index, step] of steps.entries()) batches[index].push(step);
	return batches;
};

const runHistory = async (secret: Secret, { config, name, probes, steps }: Case) => {
	const world = createWorld(secret, config);
	env.values = { BOBBIN_URL: config.bobbinUrl, UPSTREAM_TIMEOUT_MS: "0" };
	lookups.configure(config.lookupTtl, sendsNoViewer);
	vi.stubGlobal("fetch", world.upstream);
	const seen: Projection[] = [];
	for (let start = 0; start < steps.length;) {
		let end = start + 1;
		while (end < steps.length && steps[end].together) end++;
		const batch = steps
			.slice(start, end)
			.map((step) =>
				serve(
					world,
					VISITORS[step.visitor],
					PROBES[probes[step.probe % probes.length]],
					step.name ?? name,
					step.data
				)
			);
		seen.push(...(await Promise.all(batch)));
		// let streamed loads and upstream calls finish after the response
		for (let tick = 0; tick < 5; tick++) await new Promise((done) => setImmediate(done));
		start = end;
	}
	return seen;
};

const { sendsNoViewer } = await import("#lib/server/viewer.ts");

beforeAll(startFeaturePreviews);

beforeEach(() => {
	vi.useFakeTimers({ toFake: ["Date"], now: NOW });
	for (const level of ["warn", "info"] as const)
		vi.spyOn(console, level).mockImplementation(() => {});
});

afterEach(() => {
	lookups.configure(0);
	vi.useRealTimers();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

const describeStep = ({ config, name, probes, steps }: Case, index: number) => {
	const step = steps[index];
	const probe = PROBES[probes[step.probe % probes.length]];
	return `${VISITORS[step.visitor].name} asking for ${probe.path(alice.handle, step.name ?? name)}${step.data ? " (__data.json)" : ""} with ${JSON.stringify(config)}`;
};

const publicOnlyProbes = new Map([
	["/[handle]/[repo]/search", '"query":"kelp"'],
	["/[handle]/[repo]/artifacts/[rkey]", ARTIFACT],
	["/[handle]/[repo]/commit-statuses", '"' + SHA + '":']
]);

const ownerWitness = (probe: Probe, path: string) => {
	const id = probe.id;
	if (path.startsWith("/did:plc:secretrepo") && probe.kind === "page")
		return { status: 307, location: path.replace("/did:plc:secretrepo", "/alice.test/secret") };
	const git = path.match(
		/\/(info\/refs|git-(?:upload-pack|receive-pack|upload-archive))(\?.*)?$/
	);
	if (git) {
		return {
			status: 307,
			location: `https://${KNOT}/did:plc:secretrepo/${git[1]}${git[2] ?? ""}`
		};
	}
	if (id.includes("/raw/") || id.includes("/archive/"))
		return { status: 302, location: /[?&]repo=did%3Aplc%3Asecretrepo(?:&|$)/ };
	if (id.endsWith("/download/[file]"))
		return { status: 302, location: "/alice.test/secret/artifacts/3kart" };
	if (id.endsWith("/pulls/[rkey]"))
		return { status: 307, location: "/alice.test/secret/pulls/3kpull/latest" };
	if (publicOnlyProbes.has(id)) return { status: 404, body: '"message":"Not found"' };
	if (id === "/notifications") return { status: 200, body: '"readFilter":"inbox"' };
	if (id.includes("/commit/[spec=") || id.endsWith(".patch")) return { status: 200, body: PATCH };
	if (id.endsWith("/feed.atom")) return { status: 200, body: "[Commit 0123456] fixture commit" };
	if (id.endsWith("/issues/[rkey]") || id.endsWith("/ticket-ref/[rkey]"))
		return { status: 200, body: "fixture issue title" };
	if (id.includes("/pulls/[rkey]/[version]")) return { status: 200, body: "fixture pull title" };
	if (id.includes("/tree/") || id.includes("/blob/")) return { status: 200, body: FILE };
	return { status: 200, body: "did:plc:secretrepo" };
};

describe("private repo probe coverage", () => {
	it.each(PROBES.map((probe) => ({ probe, path: probe.path(alice.handle, "secret") })))(
		"reaches a real answer at $path before comparing strangers",
		async ({ probe, path }) => {
			const config = {
				lookupTtl: 60_000,
				anonymousCaching: "public, max-age=60",
				bobbinUrl: "https://api.tangled.test"
			};
			const runProbe = (secret: Secret, steps: Step[]) =>
				runHistory(secret, {
					config,
					name: "secret",
					probes: [PROBES.indexOf(probe)],
					steps
				});
			const archive = probe.id.includes("/archive/");
			const owner: Step = {
				visitor: archive ? 1 : 0,
				probe: 0,
				data: false,
				together: false
			};
			const privateSettings = probe.id.startsWith("/[handle]/[repo]/settings");
			const testSteps = privateSettings ? [owner, { ...owner, data: true }] : [owner];
			const stranger = { ...testSteps.at(-1)!, visitor: 4 };
			const repoDidPage = probe.kind === "page" && path.startsWith("/did:plc:secretrepo");
			const strangers = repoDidPage ? [stranger, stranger] : [stranger];
			if (archive) strangers.push({ ...stranger, visitor: 2 }, { ...stranger, visitor: 3 });
			if (privateSettings) strangers.unshift({ ...stranger, data: false });
			const hidden = await runProbe("private", [...testSteps, ...strangers]);
			if (repoDidPage) expect(hidden[testSteps.length].status).toBe(404);
			if (privateSettings) {
				expect(hidden[0]).toMatchObject({ status: 200, body: "<shell>" });
				const refusal = hidden[testSteps.length];
				expect(refusal.status).toBe(404);
				expect(new Headers(refusal.headers).get("content-type")).toContain("text/html");
				expect(refusal.body).toContain("<h1>404</h1>");
			}
			const member = hidden[testSteps.length - 1];
			const witness = ownerWitness(probe, path);
			expect(member.status).toBe(witness.status);
			expect(member.body).not.toContain('"rejected"');
			if (witness.body) expect(member.body).toContain(witness.body);
			if (witness.location) {
				const location = new Headers(member.headers).get("location");
				if (typeof witness.location === "string") expect(location).toBe(witness.location);
				else expect(location).toMatch(witness.location);
			}
			expect(storable(member)).toBe(false);
			if (archive) {
				const location = new Headers(member.headers).get("location")!;
				const download = await fetch(new Request(location));
				expect(download.status).toBe(200);
				expect(download.headers.get("cache-control")).toBe("no-store");
				expect(new Uint8Array(await download.arrayBuffer())).toEqual(ARCHIVE_BYTES);
				expect(vi.mocked(console.info).mock.calls.flat().join(" ")).not.toContain(
					new URL(location).searchParams.get("token")
				);
				for (const refused of hidden.slice(testSteps.length))
					expect(refused.status).toBe(404);
			}
			const missing = await runProbe("missing", strangers);
			expect(hidden.slice(testSteps.length)).toEqual(missing);
			const publicBody = publicOnlyProbes.get(probe.id);
			if (publicBody) {
				expect(member.calls.join("\n")).not.toMatch(/listArtifacts|getBlob|queryPipelines/);
				const [out] = await runProbe("private", [{ ...owner, name: "open" }]);
				expect(out.status).toBe(200);
				expect(out.body).toContain(publicBody);
			}
		}
	);
});

describe("a private repo, to anyone without access", () => {
	// cold imports take extra ticks and would reorder concurrent requests between worlds
	beforeAll(async () => {
		await Promise.all(
			PROBES.map((probe) =>
				probe.kind === "page"
					? routeNodes(probe.id)
					: routeModule(probe.id.slice(1), "+server.ts")
			)
		);
	}, 60_000);

	it("answers like a repo that doesn't exist, whatever members asked for first", async () => {
		const { numRuns, seed, verbose } = knobs();
		const reached = { membersShown: 0, strangersCompared: 0, steps: 0 };
		await fc.assert(
			fc.asyncProperty(caseArb, async (generated) => {
				const hidden = await runHistory("private", generated);
				const missing = await runHistory("missing", generated);
				reached.steps += generated.steps.length;
				generated.steps.forEach((step, index) => {
					if (!VISITORS[step.visitor].member) return void reached.strangersCompared++;
					if (!JSON.stringify(hidden[index]).includes("secretrepo")) return;
					reached.membersShown++;
					expect(
						storable(hidden[index]),
						`${describeStep(generated, index)} is cacheable`
					).toBe(false);
				});
				const batches = batchesOf(generated.steps);
				generated.steps.forEach((step, index) => {
					if (VISITORS[step.visitor].member) return;
					// a member in the same batch shifts lookup timing for strangers, so compare
					// responses only
					const alongsideMember = batches[index].some(
						(other) => VISITORS[other.visitor].member
					);
					const strip = (seen: Projection) =>
						alongsideMember ? { ...seen, calls: [] } : seen;
					expect(strip(hidden[index]), describeStep(generated, index)).toEqual(
						strip(missing[index])
					);
				});
			}),
			{ numRuns, seed }
		);
		if (verbose) console.log(reached);
		// members that never see the repo would make every comparison trivially equal
		expect(reached.membersShown).toBeGreaterThan(numRuns / 10);
		expect(reached.strangersCompared).toBeGreaterThan(numRuns);
	}, 600_000);
});
