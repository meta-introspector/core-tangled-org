import type { MiniDoc } from "#lib/api/identity.ts";
import { buildRepoCar } from "#lib/migration/repoCar.ts";
import { TOMBSTONE_COLLECTION, TOMBSTONE_RKEY } from "#lib/migration/tombstone.ts";

const STARS = 230;
const CREATED_AT = "2026-01-01T00:00:00.000Z";

// more than one applyWrites batch, so progress and batching get exercised
const mockRecords = (did: string) => [
	{
		collection: "org.tangled.actor.profile",
		rkey: "self",
		value: { $type: "org.tangled.actor.profile", description: "moved from the liar pds" }
	},
	{
		collection: "org.tangled.graph.follow",
		rkey: "did:plc:mockfollowee",
		value: { $type: "org.tangled.graph.follow", createdAt: CREATED_AT }
	},
	{
		collection: "org.tangled.repo.declaration",
		rkey: "mockrepo",
		value: { $type: "org.tangled.repo.declaration", repo: did, createdAt: CREATED_AT }
	},
	...Array.from({ length: STARS }, (_, index) => ({
		collection: "org.tangled.feed.star",
		rkey: `3mock${String(index).padStart(8, "0")}`,
		value: {
			$type: "org.tangled.feed.star",
			subject: { $type: "org.tangled.feed.star#repo", identity: `did:plc:mockrepo${index}` },
			createdAt: CREATED_AT
		}
	}))
];

export const mockLiarFetch: typeof globalThis.fetch = async (input) => {
	const request = new URL(input instanceof Request ? input.url : String(input));
	const did = request.searchParams.get("did");
	if (request.pathname !== "/xrpc/com.atproto.sync.getRepo" || !did) {
		return new Response("{}", { status: 404 });
	}
	return new Response(await buildRepoCar(did, mockRecords(did)), {
		headers: { "content-type": "application/vnd.ipld.car" }
	});
};

export const mockHydrantDoc = async (
	doc: MiniDoc,
	liarPdsUrl: string,
	fetch: typeof globalThis.fetch
): Promise<MiniDoc> => {
	if (!doc.pds) return doc;
	const url = new URL("/xrpc/com.atproto.repo.getRecord", doc.pds);
	url.searchParams.set("repo", doc.did);
	url.searchParams.set("collection", TOMBSTONE_COLLECTION);
	url.searchParams.set("rkey", TOMBSTONE_RKEY);
	const tombstoned = await fetch(url).then(
		(response) => response.ok,
		() => false
	);
	return tombstoned ? doc : { ...doc, pds: liarPdsUrl as MiniDoc["pds"] };
};
