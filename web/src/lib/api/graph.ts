import { ok } from "@atcute/client";
import { mainSchema as createRecordSchema } from "@atcute/atproto/types/repo/createRecord";
import { mainSchema as putRecordSchema } from "@atcute/atproto/types/repo/putRecord";
import { mainSchema as deleteRecordSchema } from "@atcute/atproto/types/repo/deleteRecord";
import type { Did, Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createClient } from "$lib/auth/agent";
import { ClientResponseError, type BobbinContext } from "./client";
import { jsonGet } from "./_request";
import { httpStatusFor } from "./load";
import { didFromUri, rkeyFromUri } from "./uri";
import type { VouchRecord } from "./records";
import type * as ShTangledFeedGetStar from "./lexicons/types/sh/tangled/feed/getStar";
import type * as ShTangledGraphFollow from "./lexicons/types/sh/tangled/graph/follow";
import type * as ShTangledGraphGetFollow from "./lexicons/types/sh/tangled/graph/getFollow";
import type * as ShTangledGraphListNetworkVouches from "./lexicons/types/sh/tangled/graph/listNetworkVouches";

export type FollowRecord = ShTangledGraphFollow.Main;
export type { VouchRecord };

const FOLLOW_COLLECTION: Nsid = "sh.tangled.graph.follow";
const STAR_COLLECTION: Nsid = "sh.tangled.feed.star";
const VOUCH_COLLECTION: Nsid = "sh.tangled.graph.vouch";

// a 404 response means there is no follow record. all other errors propagate.
export const getFollowRkey = async (
	ctx: BobbinContext,
	actor: string,
	subject: string
): Promise<string | null> => {
	try {
		// SAFETY: both dids come from identities the app already resolved. bobbin answers 404
		// for anything it cannot match, which the catch below turns into null.
		const { uri } = await jsonGet<ShTangledGraphGetFollow.$output>(
			ctx,
			"sh.tangled.graph.getFollow",
			{
				actor: actor as Did,
				subject: subject as Did
			} satisfies ShTangledGraphGetFollow.$params
		);
		return rkeyFromUri(uri);
	} catch (cause) {
		if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404) return null;
		throw cause;
	}
};

// a 404 response means there is no star record. all other errors propagate.
export const getStarRkey = async (
	ctx: BobbinContext,
	actor: string,
	subject: string
): Promise<string | null> => {
	try {
		// SAFETY: actor is the signed-in viewer's did, already resolved.
		const { uri } = await jsonGet<ShTangledFeedGetStar.$output>(
			ctx,
			"sh.tangled.feed.getStar",
			{
				actor: actor as Did,
				subject
			} satisfies ShTangledFeedGetStar.$params
		);
		return rkeyFromUri(uri);
	} catch (cause) {
		if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404) return null;
		throw cause;
	}
};

const createGenericRecord = async <T extends { $type: string }>(
	agent: OAuthUserAgent,
	collection: Nsid,
	record: T
): Promise<string> => {
	const rpc = createClient(agent);
	const result = await ok(
		rpc.call(createRecordSchema, {
			input: { repo: agent.sub, collection, record }
		})
	);
	return rkeyFromUri(result.uri);
};

const putGenericRecord = async <T extends { $type: string }>(
	agent: OAuthUserAgent,
	collection: Nsid,
	rkey: string,
	record: T
): Promise<string> => {
	const rpc = createClient(agent);
	const result = await ok(
		rpc.call(putRecordSchema, {
			input: { repo: agent.sub, collection, rkey, record }
		})
	);
	return rkeyFromUri(result.uri);
};

const deleteGenericRecord = async (
	agent: OAuthUserAgent,
	collection: Nsid,
	rkey: string
): Promise<void> => {
	const rpc = createClient(agent);
	await ok(
		rpc.call(deleteRecordSchema, {
			input: { repo: agent.sub, collection, rkey }
		})
	);
};

export const createFollow = (agent: OAuthUserAgent, subject: string): Promise<string> =>
	// SAFETY: subject is the did of the profile being followed, resolved before this call.
	createGenericRecord(agent, FOLLOW_COLLECTION, {
		$type: "sh.tangled.graph.follow",
		subject: subject as Did,
		createdAt: new Date().toISOString()
	});

export const deleteFollow = (agent: OAuthUserAgent, rkey: string): Promise<void> =>
	deleteGenericRecord(agent, FOLLOW_COLLECTION, rkey);

export const createStar = (agent: OAuthUserAgent, repoDid: string): Promise<string> =>
	// SAFETY: repoDid is the repo record's own did, which bobbin minted and served.
	createGenericRecord(agent, STAR_COLLECTION, {
		$type: "sh.tangled.feed.star",
		subject: {
			$type: "sh.tangled.feed.star#repo",
			did: repoDid as Did
		},
		createdAt: new Date().toISOString()
	});

export const deleteStar = (agent: OAuthUserAgent, rkey: string): Promise<void> =>
	deleteGenericRecord(agent, STAR_COLLECTION, rkey);

export type VouchKind = "vouch" | "denounce";

export interface VouchInput {
	kind: VouchKind;
	reason?: string;
	evidences?: string[];
}

interface VouchRecordInput {
	$type: "sh.tangled.graph.vouch";
	kind: VouchKind;
	createdAt: string;
	reason?: string;
	evidences?: string[];
}

export const putVouch = (
	agent: OAuthUserAgent,
	subject: string,
	input: VouchInput
): Promise<string> => {
	const record: VouchRecordInput = {
		$type: "sh.tangled.graph.vouch",
		kind: input.kind,
		createdAt: new Date().toISOString()
	};
	// the record does not include an empty reason or an empty evidence list.
	if (input.reason) record.reason = input.reason;
	if (input.evidences?.length) record.evidences = input.evidences;
	return putGenericRecord(agent, VOUCH_COLLECTION, subject, record);
};

export const deleteVouch = (agent: OAuthUserAgent, subject: string): Promise<void> =>
	deleteGenericRecord(agent, VOUCH_COLLECTION, subject);

export const getViewerVouch = async (
	ctx: BobbinContext,
	viewer: string,
	subject: string
): Promise<VouchInput | null> => {
	// SAFETY: viewer is the signed-in account's did, already resolved.
	const { items } = await jsonGet<ShTangledGraphListNetworkVouches.$output>(
		ctx,
		"sh.tangled.graph.listNetworkVouches",
		{ actor: viewer as Did, limit: 100 } satisfies ShTangledGraphListNetworkVouches.$params
	);
	const match = items.find(
		(item) => didFromUri(item.uri) === viewer && rkeyFromUri(item.uri) === subject
	);
	if (!match) return null;
	// SAFETY: listNetworkVouches only returns sh.tangled.graph.vouch records; its lexicon
	// types the item value as an open record.
	const value = match.value as VouchRecord;
	return { kind: value.kind === "denounce" ? "denounce" : "vouch", reason: value.reason };
};
