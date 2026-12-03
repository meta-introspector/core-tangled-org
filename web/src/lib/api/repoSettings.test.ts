import { beforeEach, describe, expect, it, vi } from "vitest";
import { ClientResponseError } from "@atcute/client";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { clear } from "#lib/api/cache.ts";
import type { BobbinContext, CreateBobbinOptions } from "#lib/api/client.ts";
import type { RepoRecord } from "#lib/api/records.ts";
import type { Fetch } from "#lib/fetch.ts";

const manifest: RepoRecord = {
	$type: "org.tangled.repo.manifest",
	declaration: { owner: "did:plc:owner", name: "core" },
	createdAt: "2026-01-01T00:00:00Z" as never,
	description: "a forge",
	website: "https://tangled.org"
};
const manifestUri = "at://did:plc:repo/org.tangled.repo.manifest/self";
const written = {
	uri: manifestUri,
	cid: "bafyreihkszkjxz4fuml3wol5lujacnrlfhwutc2o7yj2hdsc3kr6usccyu"
};

const updateCob = vi.fn(
	async (
		_agent: unknown,
		_knot: unknown,
		_uri: unknown,
		mutate: (m: RepoRecord) => RepoRecord
	) => ({
		...written,
		value: mutate(manifest)
	})
);
const createGrant = vi.fn(async () => undefined);
const eraseGrant = vi.fn(async () => undefined);
const refsWritten = {
	uri: "at://did:plc:repo/org.tangled.git.refs/self",
	cid: "bafyreib2rxk3rh6kzwq3u5ft6aqvq2tqkr4nwm7ud3ebp6m4uttaxyi6nm"
};
const knotProcedure = vi.fn(async () => refsWritten);
vi.mock("./cob", () => ({ updateCob, createGrant, eraseGrant, knotProcedure }));
const writeTokenAudience = vi.fn(async (_knot: unknown, repo: string) => repo);
vi.mock("./knot", () => ({ writeTokenAudience }));

const declaration = {
	value: {
		$type: "org.tangled.repo.declaration",
		repo: "did:plc:repo",
		createdAt: "2026-01-01T00:00:00Z"
	},
	written: { uri: "at://did:plc:owner/org.tangled.repo.declaration/core", cid: "bafyold" }
};
const readRecord = vi.fn(async (_agent: unknown, _collection: unknown, rkey: string) =>
	rkey === "core" ? declaration : null
);
const createRecord = vi.fn(async () => ({
	uri: "at://did:plc:owner/org.tangled.repo.declaration/forge",
	cid: "bafynew"
}));
const deleteRecord = vi.fn(async () => undefined);
vi.mock("./write", () => ({ createRecord, deleteRecord, readRecord }));

const readPocketRecord = vi.fn(async (_ctx: unknown, _collection: unknown, _rkey: string) => null);
const putPocketRecord = vi.fn(async (..._args: unknown[]) => undefined);
const deletePocketRecord = vi.fn(async (..._args: unknown[]) => undefined);
vi.mock("./pocket", () => ({ readPocketRecord, putPocketRecord, deletePocketRecord }));

const awaitIndexedRecord = vi.fn(async () => undefined);
const awaitDeletedRecord = vi.fn(async () => true);
vi.mock("./awaitRecord", () => ({ awaitIndexedRecord, awaitDeletedRecord }));

vi.mock("$app/env", async (importOriginal) => ({
	...(await importOriginal<typeof import("$app/env")>()),
	browser: true
}));

const bobbinLookup = vi.fn<Fetch>(async () =>
	Response.json({ error: "NotFound" }, { status: 404 })
);
const call = vi.fn(async (_schema: unknown, _options: unknown) => ({ ok: true, data: undefined }));
vi.mock("./client", async (importOriginal) => {
	const actual = await importOriginal<typeof import("./client")>();
	return {
		...actual,
		createBobbinClient: (options: CreateBobbinOptions) =>
			({
				...actual.createBobbinClient({ ...options, fetch: options.fetch ?? bobbinLookup }),
				xrpc: { call }
			}) as unknown as BobbinContext
	};
});
const api = await import("./repoSettings");
const { load: loadProfilePage } = await import("../../routes/[handle]/+page.ts");
const { sendViewerCookie } = await import("./client");

const agent = { sub: "did:plc:owner" } as unknown as OAuthUserAgent;
const bobbin = "https://bobbin.test";
const repo = { uri: manifestUri, knot: "knot.test", private: false, rkey: "core" };

beforeEach(() => {
	vi.clearAllMocks();
	readPocketRecord.mockReset().mockResolvedValue(null);
	writeTokenAudience.mockReset().mockImplementation(async (_knot, repo) => repo);
});

describe("editedManifest", () => {
	it("keeps untouched fields and drops the ones an edit clears", () => {
		expect(
			api.editedManifest(manifest, { description: undefined, topics: ["svelte"] })
		).toEqual({
			$type: "org.tangled.repo.manifest",
			declaration: { owner: "did:plc:owner", name: "core" },
			createdAt: "2026-01-01T00:00:00Z",
			website: "https://tangled.org",
			topics: ["svelte"]
		});
	});

	it("drops an empty list rather than writing it", () => {
		expect(api.editedManifest(manifest, { topics: [] })).not.toHaveProperty("topics");
	});

	it("drops a defaultBranch left over from older manifests", () => {
		const onMain = { ...manifest, defaultBranch: "main" } as RepoRecord;
		expect(api.editedManifest(onMain, {})).not.toHaveProperty("defaultBranch");
	});
});

describe("editManifest", () => {
	it("does not save a spindle whose DID has no web address", async () => {
		await expect(
			api.editManifest(
				agent,
				bobbin,
				{ ...repo, private: true },
				{
					spindle: "did:plc:spindle"
				}
			)
		).rejects.toThrow("Enter a spindle hostname or its did:web identifier.");
		expect(updateCob).not.toHaveBeenCalled();
	});

	it("edits the manifest on the knot and waits for the appview", async () => {
		await api.editManifest(agent, bobbin, repo, { description: "a new forge" });

		expect(updateCob).toHaveBeenCalledWith(
			agent,
			{ knot: "knot.test", private: false },
			manifestUri,
			expect.any(Function)
		);
		expect((await updateCob.mock.results[0].value).value).toMatchObject({
			description: "a new forge"
		});
		expect(awaitIndexedRecord).toHaveBeenCalledWith(
			expect.anything(),
			expect.objectContaining(written)
		);
	});
});

describe("setDefaultBranch", () => {
	it("asks the knot to move the default branch and waits for the refs record", async () => {
		await api.setDefaultBranch(agent, bobbin, "knot.test", "did:plc:repo", "trunk");

		expect(knotProcedure).toHaveBeenCalledWith(
			agent,
			expect.anything(),
			"did:plc:repo",
			"org.tangled.git.setDefaultBranch",
			{ branch: "trunk" }
		);
		expect(awaitIndexedRecord).toHaveBeenCalledWith(expect.anything(), refsWritten);
	});
});

describe("renameRepo", () => {
	it("only edits the manifest when the record key stays the same", async () => {
		await api.renameRepo(agent, bobbin, repo, "Core");

		expect((await updateCob.mock.results[0].value).value.declaration.name).toBe("Core");
		expect(createRecord).not.toHaveBeenCalled();
		expect(deleteRecord).not.toHaveBeenCalled();
	});

	it("moves the declaration around the manifest edit", async () => {
		const order: string[] = [];
		createRecord.mockImplementationOnce(async () => {
			order.push("new declaration");
			return { uri: "at://did:plc:owner/org.tangled.repo.declaration/forge", cid: "bafynew" };
		});
		updateCob.mockImplementationOnce(async (_a, _k, _u, mutate) => {
			order.push("manifest");
			return { ...written, value: mutate(manifest) };
		});
		deleteRecord.mockImplementationOnce(async () => {
			order.push("old declaration");
		});

		await api.renameRepo(agent, bobbin, repo, "Forge");

		expect(order).toEqual(["new declaration", "manifest", "old declaration"]);
		expect(awaitIndexedRecord).toHaveBeenCalledWith(expect.anything(), {
			uri: "at://did:plc:owner/org.tangled.repo.declaration/forge",
			cid: "bafynew"
		});
		expect(createRecord).toHaveBeenCalledWith(
			agent,
			"org.tangled.repo.declaration",
			declaration.value,
			"forge"
		);
		expect(deleteRecord).toHaveBeenCalledWith(
			agent,
			"org.tangled.repo.declaration",
			"core",
			"bafyold"
		);
	});

	it("takes the new declaration back down when the knot refuses the rename", async () => {
		updateCob.mockRejectedValueOnce(
			new Error("the record key forge already belongs to another repository")
		);

		await expect(api.renameRepo(agent, bobbin, repo, "Forge")).rejects.toThrow(
			/another repository/
		);

		expect(deleteRecord).toHaveBeenCalledTimes(1);
		expect(deleteRecord).toHaveBeenCalledWith(
			agent,
			"org.tangled.repo.declaration",
			"forge",
			"bafynew"
		);
	});

	it("keeps the new declaration when the knot took the rename but the appview is slow", async () => {
		awaitIndexedRecord.mockRejectedValueOnce(new Error("The appview has not caught up yet."));

		await expect(api.renameRepo(agent, bobbin, repo, "Forge")).rejects.toThrow(/caught up/);

		expect(updateCob).toHaveBeenCalledTimes(1);
		expect(deleteRecord).not.toHaveBeenCalled();
	});

	it("refuses a name the account already has without writing anything", async () => {
		bobbinLookup.mockResolvedValueOnce(Response.json({ uri: manifestUri }));

		await expect(api.renameRepo(agent, bobbin, repo, "Taken")).rejects.toThrow(
			/already exists/
		);

		expect(createRecord).not.toHaveBeenCalled();
		expect(updateCob).not.toHaveBeenCalled();
	});
});

describe("renameRepo of a private repo", () => {
	const secret = { ...repo, private: true };
	const pocketDeclaration = declaration.value;

	it("moves the declaration inside pocket, around the manifest edit", async () => {
		const order: string[] = [];
		readPocketRecord.mockImplementation(async (_ctx, _collection, rkey) =>
			rkey === "core" ? (pocketDeclaration as never) : null
		);
		putPocketRecord.mockImplementationOnce(async () => {
			order.push("new declaration");
		});
		updateCob.mockImplementationOnce(async (_a, _k, _u, mutate) => {
			order.push("manifest");
			return { ...written, value: mutate(manifest) };
		});
		deletePocketRecord.mockImplementationOnce(async () => {
			order.push("old declaration");
		});

		await api.renameRepo(agent, bobbin, secret, "Forge");

		expect(readRecord).not.toHaveBeenCalled();
		expect(order).toEqual(["new declaration", "manifest", "old declaration"]);
		expect(putPocketRecord).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"forge",
			pocketDeclaration
		);
		expect(deletePocketRecord).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"core"
		);
		expect(createRecord).not.toHaveBeenCalled();
		expect(deleteRecord).not.toHaveBeenCalled();
		expect(awaitIndexedRecord).toHaveBeenCalledTimes(1);
	});

	it("takes the new declaration back out of pocket when the knot refuses the rename", async () => {
		readPocketRecord.mockImplementation(async (_ctx, _collection, rkey) =>
			rkey === "core" ? (pocketDeclaration as never) : null
		);
		updateCob.mockRejectedValueOnce(new Error("refused"));

		await expect(api.renameRepo(agent, bobbin, secret, "Forge")).rejects.toThrow("refused");

		expect(deletePocketRecord).toHaveBeenCalledTimes(1);
		expect(deletePocketRecord).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"forge"
		);
	});

	it("keeps the new declaration in pocket when the knot took the rename but the appview is slow", async () => {
		readPocketRecord.mockImplementation(async (_ctx, _collection, rkey) =>
			rkey === "core" ? (pocketDeclaration as never) : null
		);
		awaitIndexedRecord.mockRejectedValueOnce(new Error("The appview has not caught up yet."));

		await expect(api.renameRepo(agent, bobbin, secret, "Forge")).rejects.toThrow(/caught up/);

		expect(updateCob).toHaveBeenCalledTimes(1);
		expect(deletePocketRecord).not.toHaveBeenCalled();
	});

	it("says so when pocket has no declaration to move", async () => {
		await expect(api.renameRepo(agent, bobbin, secret, "Forge")).rejects.toThrow(
			"no declaration"
		);

		expect(putPocketRecord).not.toHaveBeenCalled();
	});

	it("refuses a public repo's name without asking the pds", async () => {
		bobbinLookup.mockResolvedValueOnce(Response.json({ uri: manifestUri }));

		await expect(api.renameRepo(agent, bobbin, secret, "Taken")).rejects.toThrow(
			/already exists/
		);

		const [[input]] = bobbinLookup.mock.calls;
		const url = new URL(input instanceof Request ? input.url : input);
		expect(url.searchParams.get("owner")).toBe(agent.sub);
		expect(url.searchParams.get("name")).toBe("taken");
		expect(readRecord).not.toHaveBeenCalled();
		expect(putPocketRecord).not.toHaveBeenCalled();
		expect(updateCob).not.toHaveBeenCalled();
	});

	it("refuses a name pocket already holds, public or private", async () => {
		readPocketRecord.mockImplementation(async () => pocketDeclaration as never);

		for (const home of [repo, secret])
			await expect(api.renameRepo(agent, bobbin, home, "Taken")).rejects.toThrow(
				/already exists/
			);

		expect(putPocketRecord).not.toHaveBeenCalled();
		expect(createRecord).not.toHaveBeenCalled();
		expect(updateCob).not.toHaveBeenCalled();
	});

	it("won't rename a private repo while pocket can't say whether the name is free", async () => {
		readPocketRecord.mockRejectedValue(new Error("pocket down"));

		await expect(api.renameRepo(agent, bobbin, secret, "Forge")).rejects.toThrow("pocket down");

		expect(updateCob).not.toHaveBeenCalled();
	});

	it("lets a public rename go ahead while pocket is down", async () => {
		readPocketRecord.mockRejectedValue(new Error("pocket down"));

		await api.renameRepo(agent, bobbin, repo, "Forge");

		expect(createRecord).toHaveBeenCalled();
	});
});

describe("collaborators", () => {
	it("are grant records on the repo, keyed by the collaborator", async () => {
		await api.addCollaborator(agent, "knot.test", "did:plc:repo", "did:plc:friend");
		expect(createGrant).toHaveBeenCalledWith(
			agent,
			"knot.test",
			"did:plc:repo",
			"org.tangled.graph.collaborator",
			"did:plc:friend"
		);

		await api.removeCollaborator(agent, "knot.test", "did:plc:repo", "did:plc:friend");
		expect(eraseGrant).toHaveBeenCalledWith(
			agent,
			"knot.test",
			"did:plc:repo",
			"org.tangled.graph.collaborator",
			"did:plc:friend"
		);
	});
});

describe("deleteRepo", () => {
	const location = {
		rkey: "core",
		ownerDid: "did:plc:owner",
		knot: "knot.test",
		name: "core",
		ownerHandle: "alice",
		repoDid: "did:plc:repo"
	};

	it("drops the declaration before asking the knot", async () => {
		const order: string[] = [];
		deleteRecord.mockImplementationOnce(async () => {
			order.push("declaration");
		});
		knotProcedure.mockImplementationOnce(async () => {
			order.push("knot");
			return refsWritten;
		});

		await api.deleteRepo(agent, bobbin, location);

		expect(order).toEqual(["declaration", "knot"]);
		expect(deleteRecord).toHaveBeenCalledWith(agent, "org.tangled.repo.declaration", "core");
		expect(knotProcedure).toHaveBeenCalledWith(
			agent,
			"knot.test",
			"did:plc:repo",
			"org.tangled.repo.deleteRepo",
			{},
			{ audience: "did:plc:repo" }
		);
		expect(awaitDeletedRecord).toHaveBeenCalledWith(
			expect.anything(),
			"at://did:plc:owner/org.tangled.repo.declaration/core"
		);
	});

	it("addresses the delete token to an older knot", async () => {
		writeTokenAudience.mockResolvedValueOnce("did:web:knot.test");

		await api.deleteRepo(agent, bobbin, location);

		expect(knotProcedure).toHaveBeenCalledWith(
			agent,
			"knot.test",
			"did:plc:repo",
			"org.tangled.repo.deleteRepo",
			{},
			{ audience: "did:web:knot.test" }
		);
	});

	it("carries on when the declaration is already gone", async () => {
		deleteRecord.mockRejectedValueOnce(
			new ClientResponseError({
				status: 400,
				data: { error: "RecordNotFound", message: "could not locate record" }
			})
		);

		await api.deleteRepo(agent, bobbin, location);

		expect(knotProcedure).toHaveBeenCalled();
	});

	it("stops when the pds refuses for another reason", async () => {
		deleteRecord.mockRejectedValueOnce(
			new ClientResponseError({ status: 500, data: { error: "InternalServerError" } })
		);

		await expect(api.deleteRepo(agent, bobbin, location)).rejects.toThrow(
			/InternalServerError/
		);
		expect(knotProcedure).not.toHaveBeenCalled();
	});

	it("reports a knot that refuses after the declaration is gone", async () => {
		knotProcedure.mockRejectedValueOnce(
			new Error("only repository owner or a knot admin may delete it")
		);

		await expect(api.deleteRepo(agent, bobbin, location)).rejects.toThrow(
			/did not delete core/
		);
		expect(awaitDeletedRecord).not.toHaveBeenCalled();
	});

	it("reports a deletion the appview has not observed", async () => {
		awaitDeletedRecord.mockResolvedValueOnce(false);

		await expect(api.deleteRepo(agent, bobbin, location)).rejects.toThrow(/appview/);
	});

	it("keeps a pocket declaration for a different repo", async () => {
		readPocketRecord.mockResolvedValue({
			...declaration.value,
			repo: "did:plc:other"
		} as never);
		await api.deleteRepo(agent, bobbin, location);

		expect(deletePocketRecord).not.toHaveBeenCalled();
	});

	it("frees the name a repo its knot published still holds in pocket", async () => {
		readPocketRecord.mockResolvedValue(declaration.value as never);
		deleteRecord.mockRejectedValueOnce(
			new ClientResponseError({
				status: 400,
				data: { error: "RecordNotFound", message: "could not locate record" }
			})
		);

		await api.deleteRepo(agent, bobbin, { ...location, private: false });

		expect(deletePocketRecord).toHaveBeenCalledWith(
			expect.anything(),
			"org.tangled.repo.declaration",
			"core"
		);
	});

	describe("a private repo", () => {
		const secret = { ...location, private: true };

		beforeEach(() => {
			readPocketRecord.mockResolvedValue(declaration.value as never);
		});

		it("goes from the knot first and then from pocket, touching neither the pds nor search engines", async () => {
			const order: string[] = [];
			knotProcedure.mockImplementationOnce(async () => {
				order.push("knot");
				return refsWritten;
			});
			deletePocketRecord.mockImplementationOnce(async () => {
				order.push("declaration");
			});

			await api.deleteRepo(agent, bobbin, secret);

			expect(order).toEqual(["knot", "declaration"]);
			expect(deletePocketRecord).toHaveBeenCalledWith(
				expect.anything(),
				"org.tangled.repo.declaration",
				"core"
			);
			expect(deleteRecord).not.toHaveBeenCalled();
			expect(awaitDeletedRecord).not.toHaveBeenCalled();
		});

		it("reloads the profile repos after bobbin hears the deletion", async () => {
			clear();
			vi.useFakeTimers();
			let indexed = true;
			const deleted = { uri: manifestUri, value: manifest };
			const remaining = {
				uri: "at://did:plc:other/org.tangled.repo.manifest/self",
				value: { ...manifest, declaration: { owner: secret.ownerDid, name: "other" } }
			};
			const fetch = vi.fn(async () =>
				Response.json({
					output: { items: indexed ? [deleted, remaining] : [remaining] },
					data: {}
				})
			);
			const loadRepos = async () => {
				const result = await loadProfilePage({
					url: new URL("https://tangled.test/alice?tab=repos"),
					fetch,
					parent: async () => ({
						publicConfig: { bobbinUrl: bobbin },
						identity: { did: secret.ownerDid, handle: secret.ownerHandle },
						auth: { did: secret.ownerDid }
					})
				} as unknown as Parameters<typeof loadProfilePage>[0]);
				if (!result || result.tab !== "repos") throw new Error("Expected the repos tab");
				return (await result.repos)?.map((repo: { repoDid?: string }) => repo.repoDid);
			};
			bobbinLookup.mockImplementation(async (input, init) => {
				if (init?.credentials !== "include")
					return Response.json({ error: "AuthRequired" }, { status: 401 });
				const url = new URL(input instanceof Request ? input.url : input);
				if (url.searchParams.get("repoDid") !== secret.repoDid)
					return Response.json({ error: "InvalidParams" }, { status: 400 });
				return indexed
					? Response.json(deleted)
					: Response.json({ error: "NotFound" }, { status: 404 });
			});
			sendViewerCookie(bobbin);
			try {
				await expect(loadRepos()).resolves.toEqual([secret.repoDid, "did:plc:other"]);
				const reposAfterDelete = api.deleteRepo(agent, bobbin, secret).then(loadRepos);
				await vi.advanceTimersByTimeAsync(0);
				indexed = false;
				await vi.advanceTimersByTimeAsync(2_000);
				await expect(reposAfterDelete).resolves.toEqual(["did:plc:other"]);
				expect(fetch).toHaveBeenCalledTimes(2);
			} finally {
				vi.useRealTimers();
				bobbinLookup.mockReset();
				sendViewerCookie(null);
				clear();
			}
		});

		it("keeps the declaration while the knot still has the repo", async () => {
			knotProcedure.mockRejectedValueOnce(new Error("only the owner may delete it"));

			await expect(api.deleteRepo(agent, bobbin, secret)).rejects.toThrow(/did not delete/);

			expect(deletePocketRecord).not.toHaveBeenCalled();
		});

		it("says when the name is still held in pocket after the repo is gone", async () => {
			deletePocketRecord.mockRejectedValueOnce(new Error("pocket down"));

			await expect(api.deleteRepo(agent, bobbin, secret)).rejects.toThrow(/pocket down/);
		});
	});
});
