import { afterEach, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { importFromUrl, importGitHubRepos } from "#lib/api/githubImport.ts";
import { PRIVATE_REPOS_CAPABILITY } from "#lib/api/knot.ts";
import { getMigrationTask, listMigrationTasks, retryMigrationJob } from "#lib/api/migrator.ts";
import { didOf } from "#lib/api/syntax.ts";
import { loginScopeFor } from "#lib/oauth-client-metadata.ts";
import type { Fetch } from "#lib/fetch.ts";
import type { GitHubRepo } from "#lib/github.ts";

vi.mock("$app/env", () => ({ browser: true }));
vi.mock("#lib/auth.svelte.ts", () => ({ getBrowserAuth: () => ({ pocketServiceDid }) }));

const bobbinUrl = "https://bobbin.test";
const migratorUrl = "https://migrator.test";
const pocketServiceDid = didOf("did:web:web.test");
const ownerDid = didOf("did:plc:owner");
const destination = { ownerDid, ownerHandle: "owner.test", knot: "knot.test" };
const origin = "https://github.com";
const repo: GitHubRepo = {
	id: 1,
	name: "SourceRepo",
	fullName: "owner/SourceRepo",
	description: null,
	cloneUrl: `${origin}/owner/SourceRepo.git`,
	htmlUrl: `${origin}/owner/SourceRepo`,
	defaultBranch: "main"
};

const knotCapabilities: Record<string, string[]> = {
	"knot.test": ["tangled1.0", PRIVATE_REPOS_CAPABILITY],
	"old.test": ["tangled1.0", "knot-acl"]
};

const fixture = () => {
	const handle = vi.fn(async (_path: string, _init: RequestInit) =>
		Response.json({ token: "jwt" })
	);
	const agent = {
		sub: ownerDid,
		handle,
		session: {
			token: {
				scope: loginScopeFor({
					pocket: pocketServiceDid,
					migrator: didOf("did:web:migrator.test")
				})
			}
		}
	} as unknown as OAuthUserAgent;
	const bobbin = vi.fn<Fetch>(async (input) => {
		const probed = String(input).match(/^\/_internal\/knot\/(.+)$/)?.[1];
		if (probed !== undefined) {
			const capabilities = knotCapabilities[probed];
			return capabilities
				? Response.json({ capabilities })
				: Response.json({ error: "KnotUnreachable" }, { status: 502 });
		}
		if (String(input).endsWith(".getPreferences")) return Response.json({ preferences: [] });
		if (String(input).endsWith(".putPreferences")) return new Response(null, { status: 200 });
		return Response.json({ error: "NotFound" }, { status: 404 });
	});
	vi.stubGlobal("fetch", bobbin);
	const broker = vi.fn<Fetch>(async () => Response.json({ id: "task", jobs: [] }));
	const opts = { bobbinUrl, fetch: broker };
	const jobs = () => JSON.parse(String(broker.mock.calls[0]?.[1]?.body)).jobs;
	return { agent, handle, bobbin, broker, opts, jobs };
};

afterEach(() => vi.unstubAllGlobals());

it("forces a private destination for private GitHub sources and preserves public-source choices", async () => {
	const { agent, opts, jobs } = fixture();
	await importGitHubRepos(
		agent,
		migratorUrl,
		origin,
		[
			{ ...destination, repo: { ...repo, private: true } },
			{
				...destination,
				repo: { ...repo, private: true },
				name: "PrivateCopy",
				visibility: "public"
			},
			{ ...destination, repo, name: "PublicSource" },
			{ ...destination, repo, name: "HiddenPublicSource", visibility: "private" }
		],
		opts
	);
	expect(jobs()).toMatchObject([
		{ name: repo.name, private: true, visibility: "private" },
		{ name: "PrivateCopy", private: true, visibility: "private" },
		{ name: "PublicSource", visibility: "public" },
		{ name: "HiddenPublicSource", visibility: "private" }
	]);
	expect(jobs()[2]).not.toHaveProperty("private");
});

it("defaults a git url destination to public", async () => {
	const { agent, bobbin, opts, jobs } = fixture();
	await importFromUrl(
		agent,
		migratorUrl,
		{ ...destination, sourceUrl: repo.cloneUrl, name: repo.name },
		opts
	);
	expect(jobs()[0]).toMatchObject({ visibility: "public" });
	expect(jobs()[0]).not.toHaveProperty("private");
	expect(bobbin).not.toHaveBeenCalled();
});

it("checks the lowercase private name and remembers its knot before submitting, without naming it to the pds", async () => {
	const { agent, handle, bobbin, broker, opts, jobs } = fixture();
	await importFromUrl(
		agent,
		migratorUrl,
		{
			...destination,
			sourceUrl: repo.cloneUrl,
			name: "HiddenCopy",
			visibility: "private"
		},
		opts
	);
	expect(jobs()[0]).toMatchObject({ visibility: "private" });
	expect(jobs()[0]).not.toHaveProperty("private");
	const pocket = bobbin.mock.calls.find(([url]) => String(url).includes("pocket.getRecord"));
	expect(pocket?.[0]).toBeDefined();
	expect(new URL(String(pocket![0])).searchParams.get("rkey")).toBe("hiddencopy");
	const pref = bobbin.mock.calls.findIndex(([url]) =>
		String(url).endsWith("pocket.putPreferences")
	);
	expect(pref).toBeGreaterThan(-1);
	expect(JSON.parse(String(bobbin.mock.calls[pref][1]?.body)).preferences).toEqual([
		{
			$type: "org.tangled.temp.actor.defs#privateKnotsPref",
			items: [{ id: "knot.test", value: "knot.test" }]
		}
	]);
	expect(bobbin.mock.invocationCallOrder[pref]).toBeLessThan(broker.mock.invocationCallOrder[0]);
	for (const [path] of handle.mock.calls) {
		const url = new URL(path, "https://pds.test");
		expect(url.pathname).toBe("/xrpc/com.atproto.server.getServiceAuth");
		expect(path.toLowerCase()).not.toContain("hiddencopy");
		if (url.searchParams.get("lxm")?.startsWith("com.bad-example.pocket."))
			expect(url.searchParams.get("aud")).toBe(`${pocketServiceDid}#tangled_pocket`);
	}
});

it("brokers a private source retry with pinned service auth but no github token in the browser", async () => {
	const { agent, handle, broker } = fixture();
	await retryMigrationJob(
		agent,
		migratorUrl,
		{ taskId: "task", jobId: "1" },
		{
			privateSource: true,
			fetch: broker
		}
	);
	expect(broker).toHaveBeenCalledTimes(1);
	const [[url, request]] = broker.mock.calls;
	expect(url).toBe("/_internal/github/migrator/retryJob");
	expect(new Headers(request?.headers).get("authorization")).toBe("Bearer jwt");
	expect(JSON.parse(String(request?.body))).toEqual({ taskId: "task", jobId: "1" });
	const [[path]] = handle.mock.calls;
	const mint = new URL(path, "https://pds.test");
	expect(mint.pathname).toBe("/xrpc/com.atproto.server.getServiceAuth");
	expect(mint.searchParams.get("aud")).toBe("did:web:migrator.test#tangled_migrator");
	expect(mint.searchParams.get("lxm")).toBe("org.tangled.temp.migrator.retryJob");
});

it("reads migration tasks directly, not through the pds that minted the scoped token", async () => {
	const { agent, handle, bobbin } = fixture();
	const task = { id: "task", jobs: [{ name: "HiddenCopy", visibility: "private" }] };
	bobbin
		.mockResolvedValueOnce(Response.json(task))
		.mockResolvedValueOnce(Response.json({ tasks: [task] }));
	await expect(getMigrationTask(agent, migratorUrl, "task")).resolves.toEqual(task);
	await expect(listMigrationTasks(agent, migratorUrl)).resolves.toEqual([task]);
	for (const [[path], method] of handle.mock.calls.map(
		(call, i) => [call, ["getTask", "listTasks"][i]] as const
	)) {
		const mint = new URL(path, "https://pds.test");
		expect(mint.pathname).toBe("/xrpc/com.atproto.server.getServiceAuth");
		expect(mint.searchParams.get("aud")).toBe("did:web:migrator.test#tangled_migrator");
		expect(mint.searchParams.get("lxm")).toBe(`org.tangled.temp.migrator.${method}`);
	}
	expect(bobbin.mock.calls.map(([url]) => new URL(String(url)).origin)).toEqual([
		migratorUrl,
		migratorUrl
	]);
});

it("does not submit a task after a private name check finds an existing declaration", async () => {
	const { agent, bobbin, opts, broker } = fixture();
	bobbin.mockImplementation(async (url) =>
		String(url).includes("pocket.getRecord")
			? Response.json({ value: { repo: "did:plc:existing" } })
			: Response.json({ error: "NotFound" }, { status: 404 })
	);
	await expect(
		importFromUrl(
			agent,
			migratorUrl,
			{ ...destination, sourceUrl: repo.cloneUrl, name: "HiddenCopy", visibility: "private" },
			opts
		)
	).rejects.toThrow("already exists");
	expect(broker).not.toHaveBeenCalled();
});

it.each([
	["doesn't advertise private repos", "old.test"],
	["can't be asked", "down.test"]
])("submits no private import to a knot that %s, and writes nothing", async (_, knot) => {
	const imports = [
		(agent: OAuthUserAgent, opts: object) =>
			importFromUrl(
				agent,
				migratorUrl,
				{
					...destination,
					knot,
					sourceUrl: repo.cloneUrl,
					name: "Hidden",
					visibility: "private"
				},
				opts
			),
		(agent: OAuthUserAgent, opts: object) =>
			importGitHubRepos(
				agent,
				migratorUrl,
				origin,
				[{ ...destination, knot, repo: { ...repo, private: true } }],
				opts
			),
		(agent: OAuthUserAgent, opts: object) =>
			importGitHubRepos(
				agent,
				migratorUrl,
				origin,
				[
					{ ...destination, repo, name: "Fine", visibility: "private" },
					{ ...destination, knot, repo, name: "Hidden", visibility: "private" }
				],
				opts
			)
	];
	for (const start of imports) {
		const { agent, bobbin, broker, opts } = fixture();
		await expect(start(agent, opts)).rejects.toThrow();
		expect(broker).not.toHaveBeenCalled();
		expect(bobbin.mock.calls.map(([url]) => String(url))).not.toContainEqual(
			expect.stringMatching(/putPreferences|putRecord/)
		);
		vi.unstubAllGlobals();
	}
});

it("imports publicly onto a knot that can't host private repos", async () => {
	const { agent, broker, opts, jobs } = fixture();
	await importFromUrl(
		agent,
		migratorUrl,
		{ ...destination, knot: "old.test", sourceUrl: repo.cloneUrl, name: repo.name },
		opts
	);
	expect(broker).toHaveBeenCalledOnce();
	expect(jobs()[0]).toMatchObject({ visibility: "public" });
});
