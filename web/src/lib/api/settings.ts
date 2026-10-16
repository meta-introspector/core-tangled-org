import { now as tidNow } from "@atcute/tid";
import type { Cid, ResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { jsonGet } from "#lib/api/_request.ts";
import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { nsidOf, recordKeyOf } from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { createRecord, deleteRecord } from "#lib/api/write.ts";
import type * as OrgTangledKeySshKey from "#lib/api/lexicons/types/org/tangled/key/sshKey.ts";

export type PublicKeyRecord = OrgTangledKeySshKey.Main;

const PUBLIC_KEY_COLLECTION = nsidOf("org.tangled.key.sshKey");
// ssh SHA256 fingerprint of the base64 key blob, matching `ssh-keygen -lf`.
export const sshFingerprint = async (pubkey: string): Promise<string | null> => {
	const parts = pubkey.trim().split(/\s+/);
	const blob = parts.length >= 2 ? parts[1] : parts[0];
	try {
		const bytes = Uint8Array.from(atob(blob), (character) => character.charCodeAt(0));
		const digest = await crypto.subtle.digest("SHA-256", bytes);
		const encoded = btoa(String.fromCharCode(...new Uint8Array(digest))).replace(/=+$/, "");
		return `SHA256:${encoded}`;
	} catch {
		return null;
	}
};

// the blob starts with the key type, so random base64 won't pass
export const isSshPublicKey = (pubkey: string): boolean => {
	const [type, blob] = pubkey.trim().split(/\s+/);
	if (!type || !blob) return false;
	try {
		const bytes = Uint8Array.from(atob(blob), (character) => character.charCodeAt(0));
		const length = new DataView(bytes.buffer).getUint32(0);
		return new TextDecoder().decode(bytes.subarray(4, 4 + length)) === type;
	} catch {
		return false;
	}
};

export interface ListedRecord<V> {
	uri: string;
	rkey: string;
	value: V;
}

interface ListResponse {
	cursor?: string;
	items: { uri: string; cid?: string; value: unknown }[];
}

const listRecords = async <V>(
	ctx: BobbinContext,
	nsid: string,
	did: string,
	init?: XrpcRequestInit
): Promise<ListedRecord<V>[]> => {
	const res = await jsonGet<ListResponse>(ctx, nsid, { subject: did }, init);
	return res.items.map((item) => ({
		uri: item.uri,
		rkey: rkeyFromUri(item.uri),
		value: item.value as V
	}));
};

export const listPubKeys = (ctx: BobbinContext, did: string, init?: XrpcRequestInit) =>
	listRecords<PublicKeyRecord>(ctx, "org.tangled.publicKey.listKeys", did, init);

export interface CreatedPubKey {
	uri: ResourceUri;
	cid: Cid;
	rkey: string;
}

export const createPubKey = async (
	agent: OAuthUserAgent,
	name: string,
	key: string
): Promise<CreatedPubKey> => {
	// the rkey is a tid the client mints, rather than one the pds assigns
	const rkey = recordKeyOf(tidNow());
	const { uri, cid } = await createRecord(
		agent,
		PUBLIC_KEY_COLLECTION,
		{
			$type: "org.tangled.key.sshKey",
			name,
			publicKey: key,
			createdAt: new Date().toISOString()
		},
		rkey
	);
	return { uri, cid, rkey };
};

export const deletePubKey = async (
	agent: OAuthUserAgent,
	rkey: string
): Promise<{ uri: ResourceUri }> => {
	const uri = `at://${agent.sub}/${PUBLIC_KEY_COLLECTION}/${rkey}` as ResourceUri;
	await deleteRecord(agent, PUBLIC_KEY_COLLECTION, recordKeyOf(rkey));
	return { uri };
};
