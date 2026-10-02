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
import type * as ShTangledFeedReaction from "$lib/api/lexicons/types/sh/tangled/feed/reaction";

export type ReactionRecord = ShTangledFeedReaction.Main;
type KnotReactionRecord = OrgTangledFeedReaction.Main;

export const REACTION_COLLECTION = "sh.tangled.feed.reaction" as Nsid;
const KNOT_REACTION_COLLECTION = "org.tangled.feed.reaction" as Nsid;

export interface ViewerReaction {
	uri: string;
	cid?: Cid;
}

export const react = async (
	agent: OAuthUserAgent,
	knot: URL | undefined,
	subject: { uri: string; cid?: string },
	reaction: ReactionRecord["reaction"]
): Promise<ViewerReaction> => {
	const createdAt = new Date().toISOString();
	if (!knot) {
		const record: ReactionRecord = {
			$type: "sh.tangled.feed.reaction",
			subject: subject.uri as ReactionRecord["subject"],
			reaction,
			createdAt
		};
		return putRecord(agent, REACTION_COLLECTION, tidNow(), record);
	}
	const ref = cobRefOf(subject);
	const record: KnotReactionRecord = {
		$type: "org.tangled.feed.reaction",
		subject: ref,
		reaction,
		createdAt
	};
	const { repo } = parseCanonicalResourceUri(ref.uri);
	return createCob(agent, knot, repo, KNOT_REACTION_COLLECTION, record);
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
