import { parseCanonicalResourceUri, type Cid, type Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { now as tidNow } from "@atcute/tid";
import type { BobbinContext, XrpcRequestInit } from "$lib/api/client";
import { jsonGet } from "$lib/api/_request";
import type { RecordView } from "$lib/api/records";
import { cobRefOf, createCob, eraseCob } from "$lib/api/cob";
import { rkeyFromUri } from "$lib/api/uri";
import { deleteRecord, putRecord } from "$lib/api/write";
import type * as OrgTangledFeedReaction from "$lib/api/lexicons/types/org/tangled/feed/reaction";

export type ReactionRecord = OrgTangledFeedReaction.Main;

export const REACTION_COLLECTION = "org.tangled.feed.reaction" as Nsid;

export interface ViewerReaction {
	uri: string;
	cid?: Cid;
}

// without a knot this is a string reaction on the writer's pds
export const react = async (
	agent: OAuthUserAgent,
	knot: URL | undefined,
	subject: { uri: string; cid?: string },
	reaction: ReactionRecord["reaction"]
): Promise<ViewerReaction> => {
	const ref = cobRefOf(subject);
	const record: ReactionRecord = {
		$type: "org.tangled.feed.reaction",
		subject: ref,
		reaction,
		createdAt: new Date().toISOString()
	};
	if (!knot) return putRecord(agent, REACTION_COLLECTION, tidNow(), record);
	const { repo } = parseCanonicalResourceUri(ref.uri);
	return createCob(agent, knot, repo, REACTION_COLLECTION, record);
};

export const unreact = async (
	agent: OAuthUserAgent,
	knot: URL | undefined,
	mine: ViewerReaction
): Promise<void> => {
	if (!knot) return deleteRecord(agent, REACTION_COLLECTION, rkeyFromUri(mine.uri));
	await eraseCob(agent, knot, cobRefOf(mine));
};

export interface ReactionListPage {
	cursor?: string | null;
	items: RecordView<ReactionRecord>[];
}

export const listReactions = (
	ctx: BobbinContext,
	subject: string,
	filter: { limit?: number; cursor?: string; order?: "asc" | "desc" } = {},
	init?: XrpcRequestInit
) => jsonGet<ReactionListPage>(ctx, "sh.tangled.feed.listReactions", { subject, ...filter }, init);
