import {
	parseCanonicalResourceUri,
	type CanonicalResourceUri,
	type Nsid,
	type ResourceUri
} from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import type { BobbinContext, XrpcRequestInit } from "$lib/api/client";
import { jsonGet } from "$lib/api/_request";
import type { RecordView } from "$lib/api/records";
import { createCob, eraseCob, updateCob, type CobRecord, type CobRef } from "$lib/api/cob";
import { deleteRecord, putRecord } from "$lib/api/write";
import type * as OrgTangledFeedComment from "$lib/api/lexicons/types/org/tangled/feed/comment";
import type * as ShTangledFeedComment from "$lib/api/lexicons/types/sh/tangled/feed/comment";
import type * as ShTangledFeedDefs from "$lib/api/lexicons/types/sh/tangled/feed/defs";

export type CommentRecord = ShTangledFeedComment.Main;
export type KnotCommentRecord = OrgTangledFeedComment.Main;

const COMMENT_COLLECTION = "sh.tangled.feed.comment" as Nsid;
const KNOT_COMMENT_COLLECTION = "org.tangled.feed.comment" as Nsid;

export const putComment = async (
	agent: OAuthUserAgent,
	rkey: string,
	record: CommentRecord
): Promise<RecordView<CommentRecord>> => {
	const { uri, cid } = await putRecord(agent, COMMENT_COLLECTION, rkey, record);
	return { uri, cid, value: record };
};

export const deleteComment = async (
	agent: OAuthUserAgent,
	rkey: string
): Promise<{ uri: ResourceUri }> => {
	const uri = `at://${agent.sub}/${COMMENT_COLLECTION}/${rkey}` as ResourceUri;
	await deleteRecord(agent, COMMENT_COLLECTION, rkey);
	return { uri };
};

// subject and replyTo have to name the current version or the knot refuses
export const createComment = async (
	agent: OAuthUserAgent,
	knot: URL,
	{ subject, replyTo, text }: { subject: CobRef; replyTo?: CobRef; text: string }
): Promise<CobRecord<KnotCommentRecord>> => {
	const record: KnotCommentRecord = {
		$type: "org.tangled.feed.comment",
		subject: { $type: "com.atproto.repo.strongRef", ...subject },
		replyTo,
		body: { $type: "org.tangled.markup.markdown", text },
		createdAt: new Date().toISOString()
	};
	const { repo } = parseCanonicalResourceUri(subject.uri);
	return {
		...(await createCob(agent, knot, repo, KNOT_COMMENT_COLLECTION, record)),
		value: record
	};
};

export const editComment = (
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	text: string
): Promise<CobRecord<KnotCommentRecord>> =>
	updateCob<KnotCommentRecord>(agent, knot, uri, (current) => ({
		...current,
		body: { ...current.body, text }
	}));

export const eraseComment = (agent: OAuthUserAgent, knot: URL, from: CobRef): Promise<void> =>
	eraseCob(agent, knot, from);

export interface CommentListPage {
	cursor?: string | null;
	items: ShTangledFeedDefs.CommentView[];
}

export const listComments = (
	ctx: BobbinContext,
	subject: string,
	filter: { limit?: number; cursor?: string; order?: "asc" | "desc" } = {},
	init?: XrpcRequestInit
) => jsonGet<CommentListPage>(ctx, "sh.tangled.feed.listComments", { subject, ...filter }, init);
