import { ok } from "@atcute/client";
import { mainSchema as applyWritesSchema } from "@atcute/atproto/types/repo/applyWrites";
import { mainSchema as listRecordsSchema } from "@atcute/atproto/types/repo/listRecords";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { clear } from "#lib/api/cache.ts";
import { createRecord, readRecord } from "#lib/api/write.ts";
import type { Nsid, Rkey } from "#lib/api/syntax.ts";
import { createClient } from "#lib/auth/agent.ts";
import { missingPermissions, type Permission } from "#lib/auth/scopes.ts";
import { fetchLiarRepo, readLiarRecords, type LiarRecord } from "#lib/migration/liar.ts";
import { sameOrigin } from "#lib/migration/status.ts";
import { TOMBSTONE_COLLECTION, TOMBSTONE_RKEY, tombstoneRecord } from "#lib/migration/tombstone.ts";

// xrpc-server's default json body limit is 100 kb
const MAX_WRITES = 100;
const MAX_BATCH_BYTES = 90 * 1024;
const LIST_PAGE = 100;

export interface ImportProgress {
	phase: "reading" | "importing" | "finalizing";
	done: number;
	total: number;
}

export class MigrationScopeError extends Error {
	readonly missing: readonly Permission[];
	constructor(missing: readonly Permission[]) {
		super("Tangled needs your permission to write these records to your PDS.");
		this.name = "MigrationScopeError";
		this.missing = missing;
	}
}

interface CreateWrite {
	$type: "com.atproto.repo.applyWrites#create";
	collection: Nsid;
	rkey: Rkey;
	value: LiarRecord["value"];
}

export const missingImportScopes = (
	scope: string,
	collections: Iterable<Nsid>
): readonly Permission[] =>
	missingPermissions(
		scope,
		[...new Set([...collections, TOMBSTONE_COLLECTION])].map((collection): Permission => ({
			resource: "repo",
			collection,
			actions: ["create"]
		}))
	);

export const batchWrites = (writes: readonly CreateWrite[]): CreateWrite[][] => {
	const encoder = new TextEncoder();
	const batches: CreateWrite[][] = [];
	let current: CreateWrite[] = [];
	let bytes = 0;
	for (const write of writes) {
		const size = encoder.encode(JSON.stringify(write)).length;
		if (
			current.length > 0 &&
			(current.length >= MAX_WRITES || bytes + size > MAX_BATCH_BYTES)
		) {
			batches.push(current);
			current = [];
			bytes = 0;
		}
		current.push(write);
		bytes += size;
	}
	if (current.length > 0) batches.push(current);
	return batches;
};

const existingRkeys = async (
	agent: OAuthUserAgent,
	collection: Nsid,
	signal?: AbortSignal
): Promise<Set<string>> => {
	const client = createClient(agent);
	const rkeys = new Set<string>();
	let cursor: string | undefined;
	do {
		const page = await ok(
			client.call(listRecordsSchema, {
				params: { repo: agent.sub, collection, limit: LIST_PAGE, cursor },
				signal
			})
		);
		for (const record of page.records)
			rkeys.add(record.uri.slice(record.uri.lastIndexOf("/") + 1));
		cursor = page.records.length === 0 ? undefined : page.cursor;
	} while (cursor);
	return rkeys;
};

// existing records win so a retry never rewinds an edit
const writesToMake = async (
	agent: OAuthUserAgent,
	records: readonly LiarRecord[],
	signal?: AbortSignal
): Promise<CreateWrite[]> => {
	const collections = [...new Set(records.map((record) => record.collection))];
	const existing = new Map<Nsid, Set<string>>(
		await Promise.all(
			collections.map(
				async (collection) =>
					[collection, await existingRkeys(agent, collection, signal)] as const
			)
		)
	);
	return records
		.filter((record) => !existing.get(record.collection)?.has(record.rkey))
		.map((record) => ({
			$type: "com.atproto.repo.applyWrites#create",
			collection: record.collection,
			rkey: record.rkey,
			value: record.value
		}));
};

// goes last, hydrant drops the user from liar as soon as it sees this
const writeTombstone = async (agent: OAuthUserAgent): Promise<void> => {
	if (await readRecord(agent, TOMBSTONE_COLLECTION, TOMBSTONE_RKEY)) return;
	await createRecord(agent, TOMBSTONE_COLLECTION, tombstoneRecord(), TOMBSTONE_RKEY);
};

export const importFromLiar = async (
	agent: OAuthUserAgent,
	{
		liarPdsUrl,
		fetch,
		signal,
		onProgress
	}: {
		liarPdsUrl: string;
		fetch?: typeof globalThis.fetch;
		signal?: AbortSignal;
		onProgress?: (progress: ImportProgress) => void;
	}
): Promise<{ written: number; skipped: number }> => {
	if (sameOrigin(agent.session.info.aud, liarPdsUrl)) {
		throw new Error(
			"Your account's PDS is the migration source, so there is nowhere to move your data."
		);
	}

	onProgress?.({ phase: "reading", done: 0, total: 0 });
	const records = await readLiarRecords(
		await fetchLiarRepo(liarPdsUrl, agent.sub, { fetch, signal })
	);

	const writes = await writesToMake(agent, records, signal);

	const missing = missingImportScopes(
		agent.session.token.scope,
		writes.map((write) => write.collection)
	);
	if (missing.length > 0) throw new MigrationScopeError(missing);

	const client = createClient(agent);
	let done = 0;
	onProgress?.({ phase: "importing", done, total: writes.length });
	for (const batch of batchWrites(writes)) {
		signal?.throwIfAborted();
		await ok(
			client.call(applyWritesSchema, { input: { repo: agent.sub, writes: batch }, signal })
		);
		done += batch.length;
		onProgress?.({ phase: "importing", done, total: writes.length });
	}

	signal?.throwIfAborted();
	onProgress?.({ phase: "finalizing", done, total: writes.length });
	await writeTombstone(agent);
	clear();
	return { written: writes.length, skipped: records.length - writes.length };
};
