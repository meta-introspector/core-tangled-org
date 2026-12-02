import fc from "fast-check";
import { regressions } from "#lib/testing/pbt.ts";
import { createRawSnippet, type Component } from "svelte";
import { render } from "svelte/server";
import { expect, it, vi } from "vitest";
import { NO_ACCESS } from "#lib/api/access.ts";
import { getPublicConfig } from "#lib/server/config.ts";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import type { RepoHeaderInfo } from "#lib/components/repo/types.ts";
import { renderInline } from "#lib/markup/inline.ts";
import RootError from "#routes/+error.svelte";
import { load as loadRepo } from "./+layout.server.ts";
import Layout from "./+layout@.svelte";
import Issue from "#routes/[handle]/[repo]/issues/[rkey]/+page.svelte";
import Blob from "#routes/[handle]/[repo]/blob/[ref]/[...path]/+page.svelte";
import Commit from "#routes/[handle]/[repo]/commit/[ref]/+page.svelte";
import Tag from "#routes/[handle]/[repo]/tags/[tag]/+page.svelte";
import Workflow from "#routes/[handle]/[repo]/pipelines/[pipeline]/workflow/[workflow]/+page.svelte";

const { page } = vi.hoisted(() => ({
	page: {
		params: { handle: "alice.test", repo: "secret", rkey: "1" },
		route: { id: "" },
		status: 200,
		error: undefined as { message: string } | undefined,
		url: new URL("https://tangled.test/alice.test/secret"),
		data: {
			meta: {} as { noindex?: boolean; title?: string; description?: string; image?: string }
		}
	}
}));
vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/components/repo/RepoChrome.svelte", () => ({ default: () => {} }));
vi.mock("#lib/components/repo/issues/IssueThreadView.svelte", () => ({ default: () => {} }));

vi.mock("#lib/components/repo/BlobView.svelte", () => ({ default: () => {} }));
vi.mock("#lib/components/repo/CommitView.svelte", () => ({ default: () => {} }));
vi.mock("#lib/components/repo/TagCard.svelte", () => ({ default: () => {} }));
vi.mock("#lib/components/repo/pipelines/WorkflowRunView.svelte", () => ({ default: () => {} }));

interface Surface {
	route: string;
	publicTitle: (marker: string) => string;
	child?: Component<{ data: never }>;
	data?: (marker: string) => object;
}

const surfaces: Surface[] = [
	{ route: "", publicTitle: (marker) => `${marker} by alice.test · Tangled` },
	{ route: "/tree/[ref]/[...path]", publicTitle: (marker) => `${marker} child title · Tangled` },
	{
		route: "/blob/[ref]/[...path]",
		child: Blob,
		publicTitle: (marker) => `${marker}.txt at main · alice.test/${marker} · Tangled`,
		data: (marker) => ({ blob: { path: `${marker}.txt`, ref: "main" } })
	},
	{
		route: "/commit/[ref]",
		child: Commit,
		publicTitle: (marker) => `${marker} child title · Tangled`,
		data: (marker) => ({
			commitPage: { commit: { subject: `${marker} commit` }, repoDid: "did:plc:repoproof" }
		})
	},
	{
		route: "/issues/[rkey]",
		child: Issue,
		publicTitle: (marker) => `${marker} issue title · ${marker} · Tangled`,
		data: (marker) => ({
			page: {
				kind: "ok",
				issue: { title: `${marker} issue title`, rkey: "1", createdAt: "2026-11-22" },
				summary: `${marker} issue summary`,
				comments: { total: 0 }
			}
		})
	},
	{
		route: "/tags/[tag]",
		child: Tag,
		publicTitle: (marker) => `${marker}-tag · alice.test/${marker} · Tangled`,
		data: (marker) => ({ tag: { name: `${marker}-tag` }, artifacts: [] })
	},
	{
		route: "/pipelines/[pipeline]/workflow/[workflow]",
		child: Workflow,
		publicTitle: (marker) =>
			`${marker}-workflow · Pipeline 3kpipe · alice.test/${marker} · Tangled`,
		data: (marker) => ({
			pipeline: { id: "3kpipe", sha: "abcdefabc", trigger: { kind: "manual" } },
			workflow: { name: `${marker}-workflow`, status: "success" },
			spindle: "spindle.test"
		})
	}
];

const head = async (surface: Surface, isPrivate: boolean, noindex: boolean, marker: string) => {
	page.route.id = `/[handle]/[repo]${surface.route}`;
	page.data.meta = {
		noindex,
		...(surface.route && { title: `${marker} child title · Tangled` }),
		description: `${marker} child summary`,
		image: `https://ogre.test/${marker}-child-card`
	};
	const description = `${marker} notes`;
	const repo: RepoHeaderInfo = {
		uri: "at://did:plc:repoproof/org.tangled.repo.manifest/self",
		rkey: marker,
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.test",
		knot: "knot.test",
		name: marker,
		description,
		displayDescription: { html: renderInline(description), text: description },
		repoDid: "did:plc:repoproof",
		private: isPrivate
	};
	const context = new Map([[AUTH_KEY, { agent: null } as unknown as Auth]]);
	const data = {
		repo,
		meta: page.data.meta,
		publicConfig: { ogreUrl: "https://ogre.test", bobbinUrl: "https://mirror.test" },
		viewerAccess: { canPush: false },
		...surface.data?.(marker)
	};
	const child =
		surface.child && (await render(surface.child, { props: { data: data as never }, context }));
	const { head } = await render(Layout, {
		props: {
			data: {
				repo,
				counts: { stars: 0, issues: 0, pulls: 0, forks: 0 },
				publicConfig: getPublicConfig(),
				featurePreviews: [],
				viewer: null,
				auth: null,
				viewerAccess: NO_ACCESS,
				viewerStarRkey: null,
				viewerSubscriptionRkey: null,
				source: null,
				knotInfo: { needsUpgrade: null },
				syncing: false,
				migrationPending: false,
				onboardingNudge: false,
				diffStyle: undefined,
				diffFold: undefined,
				timelineFollowing: undefined
			},
			children: createRawSnippet(() => ({ render: () => "<div></div>" }))
		},
		context
	});
	return head + (child?.head ?? "");
};

const tags = (html: string, key: string) =>
	[...html.matchAll(new RegExp(`<meta (?:name|property)="${key}" content="([^"]*)"`, "g"))].map(
		(match) => match[1]
	);

it("never writes a private repo's content to sharing, canonical, or indexing tags", async () => {
	await regressions("proptest-regressions/repo-metadata.jsonl").run(
		fc.asyncProperty(fc.nat(), fc.boolean(), async (n, noindex) => {
			const marker = `repo-canary-${n}`;
			for (const surface of surfaces) {
				const { route } = surface;
				const privateHead = await head(surface, true, noindex, marker);
				const publicHead = await head(surface, false, noindex, marker);
				expect(privateHead.match(/<title>[^<]*<\/title>/g), route).toEqual([
					`<title>${surface.publicTitle(marker)}</title>`
				]);
				expect(tags(privateHead, "robots"), route).toEqual(["noindex, nofollow"]);
				expect(privateHead, route).not.toMatch(/rel="canonical"|application\/ld\+json/);
				expect(tags(privateHead, "og:url"), route).toEqual([]);
				for (const namespace of ["og", "twitter"]) {
					expect(tags(privateHead, `${namespace}:title`), route).toEqual([
						"Private repository · Tangled"
					]);
					expect(tags(privateHead, `${namespace}:description`), route).toEqual([
						"This repository is private."
					]);
					expect(tags(privateHead, `${namespace}:image`), route).toEqual([
						"https://assets.tangled.network/og-image.jpg"
					]);
				}
				expect(tags(publicHead, "robots"), route).toEqual(
					noindex ? ["noindex, nofollow"] : []
				);
				expect(tags(publicHead, "og:title"), route).toEqual([surface.publicTitle(marker)]);
			}
		})
	);
}, 20_000);

it("doesn't emit repository discovery tags in a stranger's 404", async () => {
	const event = {
		depends: () => {},
		params: { handle: "alice.test", repo: "hidden-repo-marker" },
		parent: async () => ({ publicConfig: { bobbinUrl: "https://mirror.test" } }),
		fetch: async (input: RequestInfo | URL) => {
			const url = new URL(input instanceof Request ? input.url : input);
			if (url.pathname.endsWith("org.tangled.temp.repo.getRepoView")) {
				return Response.json(
					{ error: "RecordNotFound", message: "record not found" },
					{ status: 404 }
				);
			}
			throw new Error(`unexpected lookup ${url.pathname}`);
		}
	} as unknown as Parameters<typeof loadRepo>[0];
	const denial = await Promise.resolve(loadRepo(event)).catch((cause: unknown) => cause);
	expect(denial).toMatchObject({
		status: 404,
		body: { message: "record not found" }
	});
	page.status = 404;
	page.error = (denial as { body: { message: string } }).body;
	const { head: missingHead } = await render(RootError, {
		context: new Map([
			[AUTH_KEY, { currentUser: { did: "did:plc:stranger" } } as unknown as Auth]
		])
	});
	expect(tags(missingHead, "robots")).toEqual(["noindex"]);
	expect(missingHead).not.toMatch(
		/hidden-repo-marker|go-import|vcs:clone|forge:|application\/atom\+xml|og:/
	);
});
