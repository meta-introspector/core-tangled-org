import { fromStream } from "@atcute/repo";
import { createBobbinClient } from "#lib/api/client.ts";
import { rawGet } from "#lib/api/_request.ts";
import { nsidOf, recordKeyOf, type Nsid, type Rkey } from "#lib/api/syntax.ts";
import { TOMBSTONE_COLLECTION } from "#lib/migration/tombstone.ts";

const IMPORT_PREFIX = "org.tangled.";

export interface LiarRecord {
	collection: Nsid;
	rkey: Rkey;
	value: { $type?: string };
}

export const fetchLiarRepo = async (
	liarPdsUrl: string,
	did: string,
	{ fetch, signal }: { fetch?: typeof globalThis.fetch; signal?: AbortSignal } = {}
): Promise<ReadableStream<Uint8Array>> => {
	const ctx = createBobbinClient({ serviceUrl: liarPdsUrl, fetch });
	const response = await rawGet(ctx, "com.atproto.sync.getRepo", { did }, { signal });
	if (!response.body) throw new Error("The liar PDS sent an empty repo.");
	return response.body;
};

export const readLiarRecords = async (
	stream: ReadableStream<Uint8Array>
): Promise<LiarRecord[]> => {
	const repo = fromStream(stream);
	const records: LiarRecord[] = [];
	try {
		for await (const entry of repo) {
			if (
				!entry.collection.startsWith(IMPORT_PREFIX) ||
				entry.collection === TOMBSTONE_COLLECTION
			) {
				continue;
			}
			records.push({
				collection: nsidOf(entry.collection),
				rkey: recordKeyOf(entry.rkey),
				value: entry.record as LiarRecord["value"]
			});
		}
	} finally {
		await repo.dispose();
	}
	// without this a truncated car ends in a tombstone over records we never wrote
	if (repo.missingBlocks.length > 0) {
		throw new Error(
			`The repo from the liar PDS is incomplete (${repo.missingBlocks.length} blocks missing).`
		);
	}
	return records;
};
