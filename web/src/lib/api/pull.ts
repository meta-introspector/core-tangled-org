import { ok } from "@atcute/client";
import { mainSchema as putRecordSchema } from "@atcute/atproto/types/repo/putRecord";
import { mainSchema as deleteRecordSchema } from "@atcute/atproto/types/repo/deleteRecord";
import { mainSchema as getRecordSchema } from "@atcute/atproto/types/repo/getRecord";
import type { Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { now as tidNow } from "@atcute/tid";
import { createClient, mintServiceAuth, serviceDidForHost } from "$lib/auth/agent";
import { toResponseError } from "./_request";
import type { PullRecord, PullState, PullStatusRecord, RecordView } from "./records";

const PULL_COLLECTION: Nsid = "sh.tangled.repo.pull";
const PULL_STATUS_COLLECTION: Nsid = "sh.tangled.repo.pull.status";

export const putPull = async (
	agent: OAuthUserAgent,
	rkey: string,
	record: PullRecord
): Promise<RecordView<PullRecord>> => {
	const rpc = createClient(agent);
	const { uri, cid } = await ok(
		rpc.call(putRecordSchema, {
			input: {
				repo: agent.sub,
				collection: PULL_COLLECTION,
				rkey: rkey,
				record
			}
		})
	);
	return { uri, cid, value: record };
};

export const editPull = async (
	agent: OAuthUserAgent,
	rkey: string,
	patch: { title: string; body: string }
): Promise<RecordView<PullRecord>> => {
	const rpc = createClient(agent);
	const existing = await ok(
		rpc.call(getRecordSchema, {
			params: {
				repo: agent.sub,
				collection: PULL_COLLECTION,
				rkey: rkey
			}
		})
	);
	// SAFETY: we just read this record out of the pull collection, so it is a pull record.
	// getRecord types its value as an open record because it serves every collection.
	const record = { ...(existing.value as PullRecord), ...patch };
	const { uri, cid } = await ok(
		rpc.call(putRecordSchema, {
			input: {
				repo: agent.sub,
				collection: PULL_COLLECTION,
				rkey: rkey,
				swapRecord: existing.cid,
				record
			}
		})
	);
	return { uri, cid, value: record };
};

export const deletePull = async (agent: OAuthUserAgent, rkey: string): Promise<void> => {
	const rpc = createClient(agent);
	await ok(
		rpc.call(deleteRecordSchema, {
			input: { repo: agent.sub, collection: PULL_COLLECTION, rkey: rkey }
		})
	);
};

/**
 * Build the status record for a pull transition. Statuses are append-only: every transition is
 * a new record at a new tid, and readers accept the newest one they find.
 */
export const pullStatusRecord = (pull: string, status: PullState): PullStatusRecord => ({
	$type: "sh.tangled.repo.pull.status",
	// SAFETY: pull is the at-uri of the pull record this status belongs to.
	pull: pull as PullStatusRecord["pull"],
	status: `sh.tangled.repo.pull.status.${status}`,
	// SAFETY: toISOString emits exactly the datetime format the lexicon brands.
	createdAt: new Date().toISOString() as PullStatusRecord["createdAt"]
});

/** This function writes into the acting user's repo, not the pull author's repo. */
export const putPullStatus = async (
	agent: OAuthUserAgent,
	pull: string,
	status: PullState
): Promise<RecordView<PullStatusRecord>> => {
	const rpc = createClient(agent);
	const record = pullStatusRecord(pull, status);
	const { uri, cid } = await ok(
		rpc.call(putRecordSchema, {
			input: {
				repo: agent.sub,
				collection: PULL_STATUS_COLLECTION,
				rkey: tidNow(),
				record
			}
		})
	);
	return { uri, cid, value: record };
};

const KEEP_COMMIT_NSID = "sh.tangled.git.keepCommit";

export interface KeepCommitInput {
	/** the did of the repo where the commit lives */
	repo: string;
	/** the commit to pin */
	oid: string;
	/** the at-uri of the record that owns the keep ref. the rkey must be final. */
	record: string;
}

export const keepCommit = async (
	agent: OAuthUserAgent,
	knot: string,
	input: KeepCommitInput,
	fetch: typeof globalThis.fetch = globalThis.fetch
): Promise<{ commit: string }> => {
	const token = await mintServiceAuth(agent, {
		aud: serviceDidForHost(knot),
		lxm: KEEP_COMMIT_NSID
	});
	const response = await fetch(`https://${knot}/xrpc/${KEEP_COMMIT_NSID}`, {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			authorization: `Bearer ${token}`
		},
		body: JSON.stringify({
			repo: input.repo,
			record: input.record,
			source: { $type: `${KEEP_COMMIT_NSID}#commit`, repo: input.repo, oid: input.oid }
		})
	});
	if (!response.ok) throw await toResponseError(response);
	// SAFETY: the knot answers a successful keep-commit with the oid it wrote.
	return (await response.json()) as { commit: string };
};
