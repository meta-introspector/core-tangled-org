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
import type * as ShTangledFeedDefs from "$lib/api/lexicons/types/sh/tangled/feed/defs";

export type CommentRecord = OrgTangledFeedComment.Main;

const COMMENT_COLLECTION = "org.tangled.feed.comment" as Nsid;

// subject and replyTo have to name the current version or the knot refuses
export interface CommentDraft {
	subject: CobRef;
	replyTo?: CobRef;
	text: string;
}

const commentRecord = (
	{ subject, replyTo, text }: CommentDraft,
	createdAt = new Date().toISOString()
): CommentRecord => ({
	$type: "org.tangled.feed.comment",
	subject: { $type: "com.atproto.repo.strongRef", ...subject },
	replyTo,
	body: { $type: "org.tangled.markup.markdown", text },
	createdAt
});

export const putComment = async (
	agent: OAuthUserAgent,
	rkey: string,
	draft: CommentDraft,
	createdAt?: string
): Promise<RecordView<CommentRecord>> => {
	const record = commentRecord(draft, createdAt);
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

export const createComment = async (
	agent: OAuthUserAgent,
	knot: URL,
	draft: CommentDraft
): Promise<CobRecord<CommentRecord>> => {
	const record = commentRecord(draft);
	const { repo } = parseCanonicalResourceUri(draft.subject.uri);
	return { ...(await createCob(agent, knot, repo, COMMENT_COLLECTION, record)), value: record };
};

export const editComment = (
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	text: string
): Promise<CobRecord<CommentRecord>> =>
	updateCob<CommentRecord>(agent, knot, uri, (current) => ({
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
