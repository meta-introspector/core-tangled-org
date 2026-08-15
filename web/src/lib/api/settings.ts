import { ok } from "@atcute/client";
import { now as tidNow } from "@atcute/tid";
import { mainSchema as createRecordSchema } from "@atcute/atproto/types/repo/createRecord";
import { mainSchema as deleteRecordSchema } from "@atcute/atproto/types/repo/deleteRecord";
import type { Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createClient } from "$lib/auth/agent";
import { jsonGet } from "./_request";
import type { BobbinContext, XrpcRequestInit } from "./client";
import { rkeyFromUri } from "./uri";
import type * as ShTangledPublicKey from "./lexicons/types/sh/tangled/publicKey";

export type PublicKeyRecord = ShTangledPublicKey.Main;

const PUBLIC_KEY_COLLECTION: Nsid = "sh.tangled.publicKey";

export interface ListedRecord<V> {
	uri: string;
	rkey: string;
	value: V;
}

interface ListResponse<V> {
	cursor?: string;
	items: { uri: string; cid?: string; value: V }[];
}

const listRecords = async <V>(
	ctx: BobbinContext,
	nsid: string,
	did: string,
	init?: XrpcRequestInit
): Promise<ListedRecord<V>[]> => {
	const res = await jsonGet<ListResponse<V>>(ctx, nsid, { subject: did }, init);
	return res.items.map((item) => ({
		uri: item.uri,
		rkey: rkeyFromUri(item.uri),
		value: item.value
	}));
};

export const listPubKeys = (ctx: BobbinContext, did: string, init?: XrpcRequestInit) =>
	listRecords<PublicKeyRecord>(ctx, "sh.tangled.publicKey.listKeys", did, init);

export const createPubKey = async (
	agent: OAuthUserAgent,
	name: string,
	key: string
): Promise<string> => {
	const rpc = createClient(agent);
	// the client mints the rkey (a TID) itself, so the PDS does not assign one.
	const rkey = tidNow();
	await ok(
		rpc.call(createRecordSchema, {
			input: {
				repo: agent.sub,
				collection: PUBLIC_KEY_COLLECTION,
				rkey: rkey,
				record: {
					$type: "sh.tangled.publicKey",
					name,
					key,
					createdAt: new Date().toISOString()
				}
			}
		})
	);
	return rkey;
};

export const deletePubKey = async (agent: OAuthUserAgent, rkey: string): Promise<void> => {
	const rpc = createClient(agent);
	await ok(
		rpc.call(deleteRecordSchema, {
			input: { repo: agent.sub, collection: PUBLIC_KEY_COLLECTION, rkey: rkey }
		})
	);
};
