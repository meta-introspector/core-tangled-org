import { describe, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import {
	batchWrites,
	importFromLiar,
	missingImportScopes,
	MigrationScopeError
} from "#lib/migration/import.ts";
import { buildRepoCar } from "#lib/migration/repoCar.ts";
import { TOMBSTONE_COLLECTION } from "#lib/migration/tombstone.ts";
import type { Nsid, Rkey } from "#lib/api/syntax.ts";

const did = "did:plc:alice";
const liarPdsUrl = "https://liar.test";
const CID = "bafyreihltcnuuyqp2jm24aqydpnlj7b6w3ogwrplomrjtg5rifv44mmjey";
const createdAt = "2026-01-01T00:00:00.000Z";

const star = (index: number) => ({
	collection: "org.tangled.feed.star",
	rkey: `3star${String(index).padStart(8, "0")}`,
	value: { $type: "org.tangled.feed.star", createdAt, index }
});

const liarFetchFor = (
	records: Parameters<typeof buildRepoCar>[1],
	options?: Parameters<typeof buildRepoCar>[2]
) => vi.fn<typeof fetch>(async () => new Response(await buildRepoCar(did, records, options)));

const fakePds = ({
	scope = "atproto repo:org.tangled.feed.star repo:org.tangled.actor.profile repo:org.tangled.shTombstone",
	aud = "https://pds.test",
	failApplyOnCall
}: { scope?: string; aud?: string; failApplyOnCall?: number } = {}) => {
	const records = new Map<string, unknown>();
	let applyCalls = 0;
	const batchSizes: number[] = [];
	const json = (body: unknown, status = 200) =>
		new Response(JSON.stringify(body), {
			status,
			headers: { "content-type": "application/json" }
		});

	const agent = {
		sub: did,
		session: { info: { aud }, token: { scope } },
		handle: async (pathname: string, init?: RequestInit) => {
			const url = new URL(pathname, "https://pds.test");
			const body = init?.body ? JSON.parse(init.body as string) : undefined;
			switch (url.pathname) {
				case "/xrpc/com.atproto.repo.listRecords": {
					const collection = url.searchParams.get("collection");
					const found = [...records.keys()].filter((key) =>
						key.startsWith(`${collection}/`)
					);
					return json({
						records: found.map((key) => ({
							uri: `at://${did}/${key}`,
							cid: CID,
							value: records.get(key)
						}))
					});
				}
				case "/xrpc/com.atproto.repo.getRecord": {
					const key = `${url.searchParams.get("collection")}/${url.searchParams.get("rkey")}`;
					return records.has(key)
						? json({ uri: `at://${did}/${key}`, cid: CID, value: records.get(key) })
						: json({ error: "RecordNotFound" }, 400);
				}
				case "/xrpc/com.atproto.repo.applyWrites": {
					applyCalls++;
					if (applyCalls === failApplyOnCall)
						return json({ error: "InternalServerError" }, 500);
					batchSizes.push(body.writes.length);
					for (const write of body.writes)
						records.set(`${write.collection}/${write.rkey}`, write.value);
					return json({});
				}
				case "/xrpc/com.atproto.repo.createRecord": {
					records.set(`${body.collection}/${body.rkey}`, body.record);
					return json({
						uri: `at://${did}/${body.collection}/${body.rkey}`,
						cid: CID
					});
				}
			}
			return json({ error: "MethodNotImplemented" }, 501);
		}
	};
	return { agent: agent as unknown as OAuthUserAgent, records, batchSizes };
};

describe("importFromLiar", () => {
	it("writes every org.tangled record in batches, then the tombstone, and skips the rest", async () => {
		const pds = fakePds();
		const phases: string[] = [];
		const fetch = liarFetchFor([
			...Array.from({ length: 250 }, (_, index) => star(index)),
			{
				collection: "org.tangled.actor.profile",
				rkey: "self",
				value: { $type: "org.tangled.actor.profile", description: "hi" }
			},
			{
				collection: "app.bsky.feed.post",
				rkey: "3post00000000",
				value: { $type: "app.bsky.feed.post", text: "x", createdAt }
			}
		]);

		const result = await importFromLiar(pds.agent, {
			liarPdsUrl,
			fetch,
			onProgress: ({ phase }) => void (phases.at(-1) === phase || phases.push(phase))
		});

		expect(result).toEqual({ written: 251, skipped: 0 });
		expect(pds.batchSizes).toEqual([100, 100, 51]);
		expect(pds.records.get("org.tangled.actor.profile/self")).toEqual({
			$type: "org.tangled.actor.profile",
			description: "hi"
		});
		expect([...pds.records.keys()].some((key) => key.startsWith("app.bsky"))).toBe(false);
		expect(pds.records.has(`${TOMBSTONE_COLLECTION}/self`)).toBe(true);
		expect(phases).toEqual(["reading", "importing", "finalizing"]);
		const requested = new URL(String(fetch.mock.calls[0]?.[0]));
		expect(requested.origin + requested.pathname).toBe(
			`${liarPdsUrl}/xrpc/com.atproto.sync.getRepo`
		);
		expect(requested.searchParams.get("did")).toBe(did);
	});

	it("resumes after a failed batch without rewriting records or tombstoning early", async () => {
		const pds = fakePds({ failApplyOnCall: 2 });
		const records = Array.from({ length: 150 }, (_, index) => star(index));
		const fetch = liarFetchFor(records);

		await expect(importFromLiar(pds.agent, { liarPdsUrl, fetch })).rejects.toThrow();
		expect(pds.records.size).toBe(100);
		expect(pds.records.has(`${TOMBSTONE_COLLECTION}/self`)).toBe(false);

		pds.records.set(`org.tangled.feed.star/${records[0]!.rkey}`, { edited: true });
		const result = await importFromLiar(pds.agent, { liarPdsUrl, fetch });

		expect(result).toEqual({ written: 50, skipped: 100 });
		expect(pds.records.get(`org.tangled.feed.star/${records[0]!.rkey}`)).toEqual({
			edited: true
		});
		expect(pds.records.has(`${TOMBSTONE_COLLECTION}/self`)).toBe(true);
	});

	it("stops before writing anything when the grant misses a collection", async () => {
		const pds = fakePds({ scope: "atproto repo:org.tangled.feed.star" });
		const fetch = liarFetchFor([
			star(0),
			{
				collection: "org.tangled.actor.profile",
				rkey: "self",
				value: { $type: "org.tangled.actor.profile" }
			}
		]);

		const failure = await importFromLiar(pds.agent, { liarPdsUrl, fetch }).catch(
			(cause: unknown) => cause
		);

		expect(failure).toBeInstanceOf(MigrationScopeError);
		expect((failure as MigrationScopeError).missing).toEqual([
			{ resource: "repo", collection: "org.tangled.actor.profile", actions: ["create"] },
			{ resource: "repo", collection: TOMBSTONE_COLLECTION, actions: ["create"] }
		]);
		expect(pds.records.size).toBe(0);
	});

	it("doesn't ask for scopes over collections that are already on the pds", async () => {
		const pds = fakePds({
			scope: "atproto repo:org.tangled.feed.star repo:org.tangled.shTombstone"
		});
		const profile = { $type: "org.tangled.actor.profile", description: "hi" };
		pds.records.set("org.tangled.actor.profile/self", profile);
		const fetch = liarFetchFor([
			star(0),
			{ collection: "org.tangled.actor.profile", rkey: "self", value: profile }
		]);

		await expect(importFromLiar(pds.agent, { liarPdsUrl, fetch })).resolves.toEqual({
			written: 1,
			skipped: 1
		});
	});

	it("refuses an incomplete repo instead of tombstoning over missing data", async () => {
		const pds = fakePds();
		const fetch = liarFetchFor([star(0)], { dropRecordBlocks: true });

		await expect(importFromLiar(pds.agent, { liarPdsUrl, fetch })).rejects.toThrow(
			"incomplete"
		);
		expect(pds.records.size).toBe(0);
	});

	it("refuses to import into the liar pds itself", async () => {
		const pds = fakePds({ aud: `${liarPdsUrl}/` });
		const fetch = liarFetchFor([star(0)]);

		await expect(importFromLiar(pds.agent, { liarPdsUrl, fetch })).rejects.toThrow(
			"nowhere to move"
		);
		expect(fetch).not.toHaveBeenCalled();
	});
});

describe("batchWrites", () => {
	const write = (size: number) => ({
		$type: "com.atproto.repo.applyWrites#create" as const,
		collection: "org.tangled.feed.star" as Nsid,
		rkey: "3aaaaaaaaaaaa" as Rkey,
		value: { $type: "org.tangled.feed.star", text: "x".repeat(size) }
	});

	it("closes a batch at the byte budget and lets one oversized record through alone", () => {
		const batches = batchWrites([
			write(40_000),
			write(40_000),
			write(40_000),
			write(200_000),
			write(10)
		]);
		expect(batches.map((batch) => batch.length)).toEqual([2, 1, 1, 1]);
	});

	it("returns nothing for nothing", () => {
		expect(batchWrites([])).toEqual([]);
	});
});

describe("missingImportScopes", () => {
	it("always asks for the tombstone collection too", () => {
		expect(
			missingImportScopes("atproto", ["org.tangled.feed.star" as Nsid]).map(
				(p) => p.resource === "repo" && p.collection
			)
		).toEqual(["org.tangled.feed.star", TOMBSTONE_COLLECTION]);
	});
});
