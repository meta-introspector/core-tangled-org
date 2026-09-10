import { describe, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import type { BobbinContext } from "$lib/api/client";
import type { RecordView, RepoRecord } from "$lib/api/records";

const putRecord = vi.fn(async () => ({
	uri: "at://did:plc:owner/sh.tangled.repo/core",
	cid: "bafynew"
}));
const deleteRecord = vi.fn(async () => undefined);
const createRecord = vi.fn(async () => ({
	uri: "at://did:plc:owner/sh.tangled.repo/core",
	cid: "bafynew"
}));
const awaitIndexedRecord = vi.fn(async () => undefined);
const awaitDeletedRecord = vi.fn(async () => true);

vi.mock("./write", () => ({ createRecord, putRecord, deleteRecord }));
vi.mock("./awaitRecord", () => ({ awaitIndexedRecord, awaitDeletedRecord }));

const call = vi.fn(async (_schema: unknown, _options: unknown) => ({ ok: true, data: undefined }));
vi.mock("./client", async (importOriginal) => ({
	...(await importOriginal<typeof import("./client")>()),
	createBobbinClient: () => ({ xrpc: { call } }) as unknown as BobbinContext
}));
vi.mock("./_request", async (importOriginal) => ({
	...(await importOriginal<typeof import("./_request")>()),
	serviceClient: () => ({ xrpc: { call } }) as unknown as BobbinContext
}));

const api = await import("./repoSettings");

const agent = { sub: "did:plc:owner" } as unknown as OAuthUserAgent;
const bobbin = "https://bobbin.test";
const view: RecordView<RepoRecord> = {
	uri: "at://did:plc:owner/sh.tangled.repo/core",
	cid: "bafyold",
	value: {
		$type: "sh.tangled.repo",
		knot: "knot.test",
		createdAt: "2026-01-01T00:00:00Z" as never,
		description: "a forge",
		website: "https://tangled.org"
	}
};

describe("editedRepoRecord", () => {
	it("keeps untouched fields and drops the ones an edit clears", () => {
		expect(
			api.editedRepoRecord(view.value, { description: undefined, topics: ["svelte"] })
		).toEqual({
			$type: "sh.tangled.repo",
			knot: "knot.test",
			createdAt: "2026-01-01T00:00:00Z",
			website: "https://tangled.org",
			topics: ["svelte"]
		});
	});

	it("drops an empty list rather than writing it", () => {
		expect(api.editedRepoRecord(view.value, { topics: [] })).not.toHaveProperty("topics");
	});
});

describe("saveRepoRecord", () => {
	it("swaps on the cid it read and waits for the appview", async () => {
		await api.saveRepoRecord(agent, bobbin, view, { description: "a forge for git" });

		expect(putRecord).toHaveBeenCalledWith(
			agent,
			"sh.tangled.repo",
			"core",
			expect.objectContaining({ description: "a forge for git" }),
			"bafyold"
		);
		expect(awaitIndexedRecord).toHaveBeenCalled();
	});
});

describe("knot procedures", () => {
	it("names the repo by DID", async () => {
		await api.setDefaultBranch(agent, "knot.test", "did:plc:repo", "trunk");
		expect(call.mock.calls.at(-1)?.[1]).toEqual({
			input: { repo: "did:plc:repo", defaultBranch: "trunk" }
		});

		await api.addCollaborator(agent, "knot.test", "did:plc:repo", "did:plc:friend");
		expect(call.mock.calls.at(-1)?.[1]).toEqual({
			input: { repo: "did:plc:repo", subject: "did:plc:friend" }
		});
	});
});

describe("deleteRepo", () => {
	it("drops the knot repository before the record", async () => {
		const order: string[] = [];
		call.mockImplementationOnce(async () => {
			order.push("knot");
			return { ok: true, data: undefined };
		});
		deleteRecord.mockImplementationOnce(async () => {
			order.push("record");
			return undefined;
		});

		await api.deleteRepo(agent, bobbin, {
			uri: view.uri,
			knot: "knot.test",
			ownerDid: "did:plc:owner",
			repoDid: "did:plc:repo"
		});

		expect(order).toEqual(["knot", "record"]);
		expect(awaitDeletedRecord).toHaveBeenCalled();
	});

	it("refuses a repository that has no DID on its knot", async () => {
		await expect(
			api.deleteRepo(agent, bobbin, {
				uri: view.uri,
				knot: "knot.test",
				ownerDid: "did:plc:owner"
			})
		).rejects.toThrow(/repo DIDs/);
	});
});
