import type { CommentListPage } from "#lib/api/comment.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import type { Sidecar } from "#lib/api/enrich.ts";
import { INVALID_HANDLE } from "#lib/api/identity.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import {
	buildCommentThreads,
	commentAuthorOf,
	commentModerationOf,
	listCommentItems,
	type CommentThread,
	type CommentView,
	type ThreadInput
} from "#lib/components/comment/comments.ts";
import { reactionGroupsOf } from "#lib/components/reaction/reactions.ts";

export const toThreadInputs = (
	items: CommentListPage["items"],
	docs: Sidecar,
	extra?: (uri: string) => Partial<CommentView>
): ThreadInput[] =>
	items.map((item): ThreadInput => {
		const author = commentAuthorOf(docs, item);
		return {
			comment: {
				uri: item.uri,
				cid: item.cid,
				rkey: rkeyFromUri(item.uri),
				authorDid: author.did,
				authorHandle: author.handle ?? INVALID_HANDLE,
				moderation: commentModerationOf(docs, item),
				createdAt: item.createdAt,
				body: item.body?.text ?? "",
				...extra?.(item.uri)
			},
			replyTo: item.replyTo?.uri ?? null,
			replyToCid: item.replyTo?.cid
		};
	});

export const loadCommentThreads = async (
	ctx: BobbinContext,
	subjectUri: string,
	viewerDid: string | undefined
): Promise<CommentThread[]> => {
	const { items, docs } = await listCommentItems(ctx, subjectUri, viewerDid);
	return buildCommentThreads(
		toThreadInputs(items, docs, (uri) => ({ reactions: reactionGroupsOf(docs, uri) }))
	);
};
