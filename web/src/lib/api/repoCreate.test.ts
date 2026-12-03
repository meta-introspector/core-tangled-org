import { afterEach, describe, expect, it, vi } from "vitest";
import { ClientResponseError } from "@atcute/client";
import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import type { BobbinContext } from "#lib/api/client.ts";
import { PRIVATE_REPOS_CAPABILITY } from "#lib/api/knot.ts";
import type { RepoCreationInput } from "#lib/api/repoCreate.ts";

const agent = {
	sub: "did:plc:alice"
} as unknown as OAuthUserAgent;

interface HarnessOptions {
	createError?: Error;
	recordError?: Error;
	putError?: Error;
	lookupError?: Error;
	publicNameTaken?: boolean;
	mirrorMisses?: number;
	emptyAnswers?: number;
	upstreamBranches?: string[];
	pocketHolds?: Record<string, unknown> | null;
	pocketReadError?: Error;
	pocketPutError?: Error;
	pocketDeleteError?: Error;
	shownMisses?: number;
	spindleError?: Error;
	capabilities?: string[] | "down";
}

afterEach(() => vi.unstubAllGlobals());

// mocks have to be installed before the module is loaded
const load = async ({
	createError,
	recordError,
	putError,
	lookupError,
	publicNameTaken = false,
	mirrorMisses = 0,
	emptyAnswers = 0,
	upstreamBranches = ["main"],
	pocketHolds = null,
	pocketReadError,
	pocketPutError,
	pocketDeleteError,
	shownMisses = 0,
	spindleError,
	capabilities = [PRIVATE_REPOS_CAPABILITY]
}: HarnessOptions = {}) => {
	vi.resetModules();
	const probes: string[] = [];
	vi.stubGlobal(
		"fetch",
		vi.fn(async (request: RequestInfo | URL) => {
			probes.push(request instanceof Request ? request.url : String(request));
			return capabilities === "down"
				? new Response(null, { status: 503 })
				: Response.json({ capabilities });
		})
	);
	const events: string[] = [];
	const records: unknown[] = [];
	const knotInputs: Record<string, unknown>[] = [];
	const knotAgents: OAuthUserAgent[] = [];
	const createRecord = vi.fn(async (_agent, _collection, record) => {
		events.push("record:create");
		if (recordError) throw recordError;
		records.push(record);
		return { uri: "at://did:plc:alice/sh.tangled.repo/demo", cid: "initial-cid" };
	});
	const runCalls: Record<string, unknown>[] = [];
	const putRecord = vi.fn(async (_agent, _collection, _rkey, record, swapRecord) => {
		events.push("record:put");
		if (putError) throw putError;
		records.push(record);
		return {
			uri: "at://did:plc:alice/sh.tangled.repo/demo",
			cid: "committed-cid",
			swapRecord
		};
	});
	const deleteRecord = vi.fn(async () => {
		events.push("record:delete");
	});

	const readRecord = vi.fn(async () => null);
	const getRepoByName = vi.fn(async (_ctx: BobbinContext, _owner: string, _name: string) => {
		if (lookupError) throw lookupError;
		if (publicNameTaken) return { uri: "at://did:plc:theirs/org.tangled.repo.manifest/self" };
		throw new ClientResponseError({
			status: 404,
			data: { error: "NotFound" },
			headers: new Headers()
		});
	});

	let misses = mirrorMisses;
	let empties = emptyAnswers;
	const listBranches = vi.fn(async (_ctx, { repo }: { repo: string }) => {
		events.push("mirror:list");
		if (repo === "did:plc:upstream")
			return { branches: upstreamBranches.map((name) => ({ name })) };
		if (misses-- > 0) throw new Error("RepoNotFound");
		return { branches: empties-- > 0 ? [] : [{ name: "main" }] };
	});

	const pocketPut = vi.fn(async (_ctx, _collection, _rkey, record) => {
		events.push("pocket:put");
		if (pocketPutError) throw pocketPutError;
		records.push(record);
	});
	const pocketRead = vi.fn(async () => {
		if (pocketReadError) throw pocketReadError;
		return pocketHolds;
	});
	const pocketDelete = vi.fn(async () => {
		events.push("pocket:delete");
		if (pocketDeleteError) throw pocketDeleteError;
	});
	const leaseOnce = vi.fn(async () => {
		events.push("lease:first");
	});
	let shown = shownMisses;
	const getRepoByRepoDid = vi.fn(async () => {
		events.push("bobbin:show");
		if (shown-- > 0) throw new Error("RepoNotFound");
		return { uri: "at://did:plc:repo/org.tangled.repo.manifest/self" };
	});
	const pingIndexNow = vi.fn();
	const mintLink = vi.fn(async () => ({
		url: "https://x-access-token:first@source.test/did:plc:upstream"
	}));
	vi.doMock("#lib/api/knotLink.ts", () => ({
		GIT_READ_LINK_METHOD: "org.tangled.git.uploadPack",
		mintLink
	}));
	const declareRepo = vi.fn(async () => {
		events.push("spindle:declare");
		if (spindleError) throw spindleError;
	});

	vi.doMock("./pocket", () => ({
		putPocketRecord: pocketPut,
		readPocketRecord: pocketRead,
		deletePocketRecord: pocketDelete
	}));
	vi.doMock("./leases", () => ({ leaseOnce }));
	vi.doMock("./records", () => ({ getRepoByName, getRepoByRepoDid }));
	vi.doMock("./indexnow", () => ({ pingIndexNow }));
	vi.doMock("./pipelineActions", () => ({ declareRepo }));
	vi.doMock("./knotmirror", () => ({ branches: listBranches }));
	vi.doMock("./write", () => ({ createRecord, putRecord, deleteRecord, readRecord }));
	vi.doMock("./client", () => ({
		ClientResponseError,
		createAuthenticatedBobbinClient: ({ bobbinUrl }: { bobbinUrl: string }) => ({
			serviceUrl: bobbinUrl
		}),
		createBobbinClient: ({
			serviceUrl,
			agent: caller
		}: {
			serviceUrl: string;
			agent?: OAuthUserAgent;
		}) => ({
			serviceUrl,
			xrpc: {
				call: async (_schema: unknown, options: { input?: Record<string, unknown> }) => {
					if (serviceUrl === "https://bobbin.test") {
						events.push("bobbin:await");
						return { ok: true, data: { status: "indexed" } };
					}
					if (caller) knotAgents.push(caller);
					if (options.input) {
						knotInputs.push(options.input);
						runCalls.push(options.input);
					}
					if (options.input && "repo" in options.input) {
						events.push("knot:delete");
						return { ok: true, data: null };
					}
					events.push("knot:create");
					if (createError) throw createError;
					return { ok: true, data: { did: "did:plc:repo" } };
				}
			}
		})
	}));

	return {
		api: await import("./repoCreate"),
		probes,
		events,
		records,
		runCalls,
		knotInputs,
		knotAgents,
		createRecord,
		putRecord,
		deleteRecord,
		readRecord,
		getRepoByName,
		listBranches,
		pocketPut,
		pocketRead,
		pocketDelete,
		leaseOnce,
		getRepoByRepoDid,
		pingIndexNow,
		mintLink,
		declareRepo
	};
};

const input = {
	ownerDid: "did:plc:alice" as Did,
	ownerHandle: "alice.test",
	name: "Demo.git",
	description: "a repo",
	defaultBranch: "main",
	knot: "knot.test",
	spindle: "spindle.test"
};

describe("repository creation", () => {
	it("uses the organization agent for the PDS record and knot creation", async () => {
		const { api, createRecord, knotAgents } = await load();
		const org = { sub: "did:plc:org" } as unknown as OAuthUserAgent;
		const result = await api.createRepo(org, "https://bobbin.test", {
			...input,
			ownerDid: "did:plc:org",
			ownerHandle: "org.test"
		});
		expect(createRecord.mock.calls[0][0]).toBe(org);
		expect(knotAgents).toEqual([org]);
		expect(result.ownerHandle).toBe("org.test");
	});
	it("rejects an organization owner paired with the controller's session", async () => {
		const { api, createRecord } = await load();
		await expect(
			api.createRepo(agent, "https://bobbin.test", {
				...input,
				ownerDid: "did:plc:org",
				ownerHandle: "org.test"
			})
		).rejects.toThrow("active account changed");
		expect(createRecord).not.toHaveBeenCalled();
	});

	it("creates the knot repo, then declares its DID under the lowercased name", async () => {
		const { api, events, records, knotInputs, createRecord } = await load();

		const creation = await api.createRepo(agent, "https://bobbin.test", input);

		expect(creation.name).toBe("Demo");
		expect(events).toEqual(["knot:create", "record:create", "bobbin:await", "mirror:list"]);
		expect(knotInputs[0]).toMatchObject({ name: "Demo", spindle: "did:web:spindle.test" });
		expect(records[0]).toMatchObject({
			$type: "org.tangled.repo.declaration",
			repo: "did:plc:repo"
		});
		expect(createRecord).toHaveBeenCalledWith(
			agent,
			"org.tangled.repo.declaration",
			expect.anything(),
			"demo"
		);
	});

	it("waits for the mirror to know the repo before handing it back", async () => {
		const { api, listBranches } = await load({ mirrorMisses: 2 });

		const creation = await api.createRepo(agent, "https://bobbin.test", input);

		expect(listBranches).toHaveBeenCalledTimes(3);
		expect(listBranches.mock.calls[0]).toEqual([
			expect.anything(),
			{ repo: "did:plc:repo", limit: 1 }
		]);
		expect(creation.repoDid).toBe("did:plc:repo");
	});

	it("waits for a fork to have the upstream's branches, not just to exist", async () => {
		const { api, listBranches } = await load({ emptyAnswers: 2 });

		await api.createRepo(agent, "https://bobbin.test", {
			...input,
			forkOf: { did: "did:plc:upstream" }
		});

		const forkReads = listBranches.mock.calls.filter(([, { repo }]) => repo === "did:plc:repo");
		expect(forkReads).toHaveLength(3);
	});

	it("doesn't wait for branches on a fork of an empty repo", async () => {
		const { api, listBranches } = await load({ emptyAnswers: Infinity, upstreamBranches: [] });

		await api.createRepo(agent, "https://bobbin.test", {
			...input,
			forkOf: { did: "did:plc:upstream" }
		});

		const forkReads = listBranches.mock.calls.filter(([, { repo }]) => repo === "did:plc:repo");
		expect(forkReads).toHaveLength(1);
	});

	it("hands the repo back anyway when the mirror never catches up", async () => {
		vi.useFakeTimers();
		try {
			const { api, events, listBranches } = await load({ mirrorMisses: Infinity });

			const creating = api.createRepo(agent, "https://bobbin.test", input);
			await vi.advanceTimersByTimeAsync(60_000);

			expect((await creating).repoDid).toBe("did:plc:repo");
			expect(listBranches.mock.calls.length).toBeGreaterThan(3);
			expect(events).not.toContain("knot:delete");
			expect(events).not.toContain("record:delete");
		} finally {
			vi.useRealTimers();
		}
	});

	it("cleans up the knot when the declaration cannot be written", async () => {
		const { api, events } = await load({ recordError: new Error("pds refused") });

		await expect(api.createRepo(agent, "https://bobbin.test", input)).rejects.toThrow(
			"pds refused"
		);

		expect(events.slice(-1)).toEqual(["knot:delete"]);
	});

	it("leaves the pds untouched when the knot rejects creation", async () => {
		const { api, events } = await load({ createError: new Error("no capacity") });

		await expect(api.createRepo(agent, "https://bobbin.test", input)).rejects.toThrow(
			"no capacity"
		);

		expect(events).not.toContain("record:create");
		expect(events).not.toContain("knot:delete");
	});

	it("refuses a name the account already has instead of failing inside the pds", async () => {
		const { api, events, getRepoByName } = await load({ publicNameTaken: true });

		await expect(api.createRepo(agent, "https://bobbin.test", input)).rejects.toThrow(
			'A repository named "Demo" already exists in your account. Choose another name.'
		);

		expect(getRepoByName).toHaveBeenCalledWith(
			expect.objectContaining({ serviceUrl: "https://bobbin.test" }),
			"did:plc:alice",
			"demo",
			undefined
		);
		expect(events).toEqual([]);
	});

	it("fails immediately when bobbin is down rather than proceeding with blind create", async () => {
		const { api } = await load({ lookupError: new Error("bobbin connection dropped") });
		await expect(api.createRepo(agent, "https://bobbin.test", input)).rejects.toThrow(
			"bobbin connection dropped"
		);
	});

	it("passes the fork upstream as a tangled source", async () => {
		const { api, knotInputs } = await load();
		await api.createRepo(agent, "https://bobbin.test", {
			...input,
			name: "fork",
			forkOf: { did: "did:plc:upstream" }
		});

		expect(knotInputs[0]).toMatchObject({
			source: { $type: "org.tangled.repo.defs#sourceTangled", did: "did:plc:upstream" }
		});
	});
});

describe("private repository creation", () => {
	const secret = { ...input, private: true };

	it("refuses a spindle whose DID has no web address before creating the repo", async () => {
		const { api, events } = await load();
		await expect(
			api.createRepo(agent, "https://bobbin.test", {
				...secret,
				spindle: "did:plc:spindle"
			})
		).rejects.toThrow("Enter a spindle hostname or its did:web identifier.");
		expect(events).toEqual([]);
	});

	it.each<{ case: string; creation: RepoCreationInput; spindle: string | null }>([
		{
			case: "hostname",
			creation: { ...secret, spindle: "spindle.test" },
			spindle: "https://spindle.test"
		},
		{
			case: "did:web identifier",
			creation: { ...secret, spindle: "did:web:spindle.test" },
			spindle: "https://spindle.test"
		},
		{ case: "public repo", creation: input, spindle: null },
		{
			case: "private repo without a spindle",
			creation: { ...secret, spindle: undefined },
			spindle: null
		}
	])(
		"declares only a configured private repo, after its first lease ($case)",
		async ({ creation, spindle }) => {
			const { api, declareRepo, events, leaseOnce } = await load();

			const { repoDid } = await api.createRepo(agent, "https://bobbin.test", creation);

			if (creation.private) {
				expect(leaseOnce).toHaveBeenCalledExactlyOnceWith(agent, {
					repoDid,
					knot: "knot.test"
				});
			} else {
				expect(leaseOnce).not.toHaveBeenCalled();
			}
			if (spindle) {
				expect(declareRepo).toHaveBeenCalledExactlyOnceWith(
					agent,
					new URL(spindle),
					repoDid
				);
				expect(events).toEqual([
					"knot:create",
					"pocket:put",
					"lease:first",
					"spindle:declare"
				]);
			} else {
				expect(declareRepo).not.toHaveBeenCalled();
				if (creation.private)
					expect(events).toEqual(["knot:create", "pocket:put", "lease:first"]);
			}
		}
	);

	it("keeps the new repo when the spindle rejects the declaration", async () => {
		const { api, events } = await load({ spindleError: new Error("spindle down") });

		const creation = await api.createRepo(agent, "https://bobbin.test", secret);

		expect(creation).toMatchObject({ repoDid: "did:plc:repo", spindleError: "spindle down" });
		expect(events).toEqual(["knot:create", "pocket:put", "lease:first", "spindle:declare"]);
	});

	it("asks the knot for a private repo and declares it in pocket, not on the pds", async () => {
		const { api, events, records, knotInputs, createRecord, readRecord, pocketPut } =
			await load();

		await api.createRepo(agent, "https://bobbin.test", secret);

		expect(knotInputs[0]).toMatchObject({ name: "Demo", private: true });
		expect(events.slice(0, 2)).toEqual(["knot:create", "pocket:put"]);
		expect(pocketPut).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"demo",
			expect.objectContaining({ $type: "org.tangled.repo.declaration", repo: "did:plc:repo" })
		);
		expect(records).toHaveLength(1);
		expect(readRecord).not.toHaveBeenCalled();
		expect(createRecord).not.toHaveBeenCalled();
	});

	it("never asks a public create's knot for a private repo", async () => {
		const { api, knotInputs } = await load();

		await api.createRepo(agent, "https://bobbin.test", input);

		expect(knotInputs[0]).not.toHaveProperty("private");
	});

	it("deletes the knot's repo and clears any kept pocket declaration when pocket refuses", async () => {
		const { api, events, leaseOnce, pocketDelete } = await load({
			pocketPutError: new Error("pocket down")
		});

		await expect(api.createRepo(agent, "https://bobbin.test", secret)).rejects.toThrow(
			"pocket down"
		);

		expect(events).toEqual(["knot:create", "pocket:put", "pocket:delete", "knot:delete"]);
		expect(pocketDelete).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"demo"
		);
		expect(leaseOnce).not.toHaveBeenCalled();
	});

	it("says so when the declaration can't be taken down, and still deletes the repo", async () => {
		const { api, events } = await load({
			pocketPutError: new Error("timed out"),
			pocketDeleteError: new Error("still down")
		});

		await expect(api.createRepo(agent, "https://bobbin.test", secret)).rejects.toThrow(
			/timed out.*the repository declaration could not be reverted: still down/
		);

		expect(events).toContain("knot:delete");
	});

	it("takes it as the organization that owns the repo, and doesn't wait for bobbin to show it", async () => {
		const { api, events, leaseOnce } = await load();
		const org = { sub: "did:plc:org" } as unknown as OAuthUserAgent;

		await api.createRepo(org, "https://bobbin.test", {
			...secret,
			ownerDid: "did:plc:org",
			ownerHandle: "org.test"
		});

		expect(leaseOnce).toHaveBeenCalledWith(org, { repoDid: "did:plc:repo", knot: "knot.test" });
		expect(events).not.toContain("bobbin:show");
	});

	it("waits until bobbin shows the repo to whoever is signed in", async () => {
		const { api, events, getRepoByRepoDid } = await load({ shownMisses: 2 });

		await api.awaitRepoShown("https://bobbin.test", "did:plc:repo" as Did);

		expect(getRepoByRepoDid).toHaveBeenCalledTimes(3);
		expect(events).toEqual(["bobbin:show", "bobbin:show", "bobbin:show"]);
	});

	it("waits for a private repo to become visible on bobbin's next tick", async () => {
		vi.useFakeTimers();
		try {
			const { api, getRepoByRepoDid } = await load();
			const visibleAt = Date.now() + 60_000;
			let confirmed = false;
			getRepoByRepoDid.mockImplementation(async () => {
				if (Date.now() < visibleAt) throw new Error("RepoNotFound");
				confirmed = true;
				return { uri: "at://did:plc:repo/org.tangled.repo.manifest/self" };
			});

			const waiting = api.awaitRepoShown("https://bobbin.test", "did:plc:repo" as Did);
			await vi.advanceTimersByTimeAsync(62_000);
			expect(confirmed, "the wait should reach bobbin's next tick").toBe(true);
			await waiting;
		} finally {
			vi.useRealTimers();
		}
	});

	it("gives up waiting without failing when bobbin never shows it", async () => {
		vi.useFakeTimers();
		try {
			const { api } = await load({ shownMisses: Infinity });

			const waiting = api.awaitRepoShown("https://bobbin.test", "did:plc:repo" as Did);
			await vi.advanceTimersByTimeAsync(80_000);

			await expect(waiting).resolves.toBeUndefined();
		} finally {
			vi.useRealTimers();
		}
	});

	it("tells search engines nothing about it", async () => {
		const { api, pingIndexNow } = await load();

		await api.createRepo(agent, "https://bobbin.test", secret);

		expect(pingIndexNow).not.toHaveBeenCalled();
	});

	it("takes no lease and pings for a public repo", async () => {
		const { api, leaseOnce, pingIndexNow } = await load();

		await api.createRepo(agent, "https://bobbin.test", input);

		expect(leaseOnce).not.toHaveBeenCalled();
		expect(pingIndexNow).toHaveBeenCalledWith("https://tangled.org/alice.test/Demo");
	});

	it("refuses a name a public repo of the account already has", async () => {
		const { api, events, readRecord } = await load({ publicNameTaken: true });

		await expect(api.createRepo(agent, "https://bobbin.test", secret)).rejects.toThrow(
			"already exists"
		);
		expect(readRecord).not.toHaveBeenCalled();
		expect(events).toEqual([]);
	});

	it("refuses a name the account already holds in pocket, public or private", async () => {
		const { api, events, pocketRead } = await load({ pocketHolds: { repo: "did:plc:theirs" } });

		for (const wanted of [secret, input])
			await expect(api.createRepo(agent, "https://bobbin.test", wanted)).rejects.toThrow(
				"already exists"
			);

		expect(pocketRead).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"demo"
		);
		expect(events).toEqual([]);
	});

	it("won't make a private repo when pocket can't say whether the name is free", async () => {
		const { api, events } = await load({ pocketReadError: new Error("pocket down") });

		await expect(api.createRepo(agent, "https://bobbin.test", secret)).rejects.toThrow(
			"pocket down"
		);
		expect(events).toEqual([]);
	});

	it("doesn't let a pocket outage block a public create", async () => {
		const { api, events } = await load({ pocketReadError: new Error("pocket down") });

		await api.createRepo(agent, "https://bobbin.test", input);

		expect(events[0]).toBe("knot:create");
	});
});

describe("repository names", () => {
	it.each(["", ".hidden", "trail.", "a/b", "a..b", "self", "bad name"])(
		"rejects %j",
		async (name) => {
			const { api } = await load();
			expect(() => api.validateRepoName(name)).toThrow();
		}
	);
});

describe("default branch names", () => {
	it.each(["main", "release/2026.10", "feat/qa-fixes", "v1"])("accepts %j", async (branch) => {
		const { api } = await load();
		expect(api.branchNameProblem(branch)).toBeUndefined();
	});

	it.each([
		"",
		"a".repeat(245),
		"é".repeat(123),
		"has space",
		"a..b",
		"-lead",
		"trail/",
		"a//b",
		"end.",
		"x.lock",
		".hidden",
		"a@{b",
		"@",
		"what?"
	])("rejects %j", async (branch) => {
		const { api } = await load();
		expect(api.branchNameProblem(branch)).toBeTypeOf("string");
	});
});

describe("private forks", () => {
	const forkOf = {
		did: "did:plc:upstream" as Did,
		privateSource: { knot: "source.test", agent: async () => agent }
	};
	const orgAgent = { sub: "did:plc:org" } as unknown as OAuthUserAgent;
	const fork = {
		...input,
		ownerDid: "did:plc:org" as Did,
		ownerHandle: "org.test",
		spindle: undefined,
		forkOf
	};

	it("uses the source reader to mint and the destination owner to create a private copy", async () => {
		const { api, mintLink, knotInputs, knotAgents, pocketPut } = await load();
		await api.createRepo(orgAgent, "https://bobbin.test", fork);

		expect(mintLink).toHaveBeenCalledExactlyOnceWith(
			agent,
			"source.test",
			forkOf.did,
			"org.tangled.git.uploadPack",
			{}
		);
		expect(knotAgents).toEqual([orgAgent]);
		expect(knotInputs[0]).toMatchObject({
			private: true,
			source: {
				$type: "org.tangled.repo.defs#sourceExternal",
				uri: "https://x-access-token:first@source.test/did:plc:upstream"
			}
		});
		expect(knotInputs[0]).not.toHaveProperty("retryImport");
		expect(pocketPut.mock.calls[0][3]).toEqual({
			$type: "org.tangled.repo.declaration",
			repo: "did:plc:repo",
			createdAt: expect.any(String)
		});
	});

	it("keeps private forks on the same knot on the tangled source flow", async () => {
		const { api, mintLink, knotInputs } = await load();
		await api.createRepo(orgAgent, "https://bobbin.test", {
			...fork,
			knot: "did:web:source.test"
		});

		expect(mintLink).not.toHaveBeenCalled();
		expect(knotInputs[0]).toMatchObject({
			private: true,
			source: { $type: "org.tangled.repo.defs#sourceTangled", did: forkOf.did }
		});
	});

	it("mints again on retry without checking the existing name or rewriting the declaration", async () => {
		const { api, mintLink, getRepoByName, pocketRead, pocketPut, knotInputs, declareRepo } =
			await load();
		await api.createRepo(orgAgent, "https://bobbin.test", fork);
		pocketRead.mockResolvedValue({ repo: "did:plc:repo" });
		mintLink.mockResolvedValueOnce({
			url: "https://x-access-token:second@source.test/did:plc:upstream"
		});
		await api.createRepo(orgAgent, "https://bobbin.test", {
			...fork,
			retryImport: true,
			spindle: "spindle.test"
		});

		expect(mintLink).toHaveBeenCalledTimes(2);
		expect(getRepoByName).toHaveBeenCalledTimes(1);
		expect(pocketRead).toHaveBeenCalledTimes(1);
		expect(pocketPut).toHaveBeenCalledTimes(1);
		expect(declareRepo).not.toHaveBeenCalled();
		expect(knotInputs[1]).toMatchObject({
			name: knotInputs[0].name,
			private: true,
			retryImport: true,
			source: {
				$type: "org.tangled.repo.defs#sourceExternal",
				uri: "https://x-access-token:second@source.test/did:plc:upstream"
			}
		});
	});

	it("does not create a same-knot fork when the caller requests a retry", async () => {
		const { api, mintLink, knotInputs } = await load();
		await expect(
			api.createRepo(orgAgent, "https://bobbin.test", {
				...fork,
				knot: "did:web:source.test",
				retryImport: true
			})
		).rejects.toThrow("Only private forks on another knot can be retried here.");
		expect(mintLink).not.toHaveBeenCalled();
		expect(knotInputs).toEqual([]);
	});

	it("does not attempt a retry without the source reader's permission", async () => {
		const { api, mintLink, knotInputs, pocketPut } = await load();
		mintLink.mockRejectedValueOnce(new Error("no source access"));
		await expect(
			api.createRepo(orgAgent, "https://bobbin.test", { ...fork, retryImport: true })
		).rejects.toThrow("Could not get read access from source.test.");
		expect(knotInputs).toEqual([]);
		expect(pocketPut).not.toHaveBeenCalled();
	});

	it("does not expose a credential echoed in a destination error", async () => {
		const { api } = await load({
			createError: new Error("https://x-access-token:first@source.test/did:plc:upstream")
		});
		const result = await api
			.createRepo(orgAgent, "https://bobbin.test", fork)
			.catch((error: Error) => error);
		expect(result).toEqual(new Error("knot.test could not start the private fork."));
		expect(result).not.toHaveProperty("cause");
	});
});

describe("private repositories on a knot that can't host them", () => {
	const orgAgent = { sub: "did:plc:org" } as unknown as OAuthUserAgent;
	const owned = { ...input, ownerDid: "did:plc:org" as Did, ownerHandle: "org.test" };
	const forkOf = {
		did: "did:plc:upstream" as Did,
		privateSource: { knot: "source.test", agent: async () => agent }
	};
	const creations: [string, RepoCreationInput][] = [
		["a private repo", { ...owned, private: true }],
		["a private fork onto another knot", { ...owned, forkOf }],
		["a private fork on the same knot", { ...owned, knot: "did:web:source.test", forkOf }],
		["a retried private fork", { ...owned, forkOf, retryImport: true }]
	];
	const knots: [string, string[] | "down"][] = [
		["doesn't advertise private repos", ["tangled1.0", "knot-acl"]],
		["can't be asked", "down"]
	];

	it.each(
		knots.flatMap(([knot, capabilities]) =>
			creations.map(([what, creation]) => ({ knot, capabilities, what, creation }))
		)
	)(
		"refuses $what when the knot $knot, before writing anything",
		async ({ capabilities, creation }) => {
			const { api, events, knotInputs, mintLink, pocketPut, leaseOnce, createRecord } =
				await load({ capabilities });

			await expect(
				api.createRepo(orgAgent, "https://bobbin.test", creation)
			).rejects.toThrow();

			expect(events).toEqual([]);
			expect(knotInputs).toEqual([]);
			expect(mintLink).not.toHaveBeenCalled();
			expect(pocketPut).not.toHaveBeenCalled();
			expect(leaseOnce).not.toHaveBeenCalled();
			expect(createRecord).not.toHaveBeenCalled();
		}
	);

	it.each(creations)("asks the destination knot before creating %s", async (_, creation) => {
		const { api, probes, knotInputs } = await load();

		await api.createRepo(orgAgent, "https://bobbin.test", creation);

		const destination = creation.knot.replace("did:web:", "");
		expect(probes).toEqual([`https://${destination}/xrpc/org.tangled.knot.describeKnot`]);
		expect(knotInputs[0]).toMatchObject({ private: true });
	});

	it("creates a public repo without asking the knot, whatever it advertises", async () => {
		const { api, probes, knotInputs } = await load({ capabilities: "down" });

		await api.createRepo(agent, "https://bobbin.test", input);

		expect(probes).toEqual([]);
		expect(knotInputs[0]).not.toHaveProperty("private");
	});
});
