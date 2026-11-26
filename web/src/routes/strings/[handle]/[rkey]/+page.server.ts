import type { ResourceUri } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "#lib/api/client.ts";
import type { RepoBlobView } from "#lib/api/blob.ts";
import { count } from "#lib/api/count.ts";
import { getStarRkey } from "#lib/api/graph.ts";
import { orNull, settle, stream } from "#lib/api/load.ts";
import { type StringRecord } from "#lib/api/records.ts";
import { profileIdentifier } from "#lib/api/identity.ts";
import { fetchStringContents, loadStringSubject } from "#lib/api/strings.ts";
import {
	loadCommentPage,
	NO_COMMENTS,
	type CommentPage
} from "#lib/components/comment/comments.ts";
import { highlightedInPage } from "#lib/components/repo/pierre.ts";
import { loadStringBlob } from "#lib/server/blob.ts";
import { stringPreview } from "#lib/seo/og.ts";
import type { PageServerLoad } from "./$types";

export interface StringPage {
	ownerHandle: string;
	ownerDid: string;
	rkey: string;
	uri: ResourceUri;
	cid?: string;
	string: StringRecord;
	preview: string;
	editContents: string | null;
	blob: RepoBlobView;
	comments: CommentPage;
	isOwner: boolean;
}

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const { handle, rkey } = event.params;
	const viewerDid = parent.auth?.did;
	const subject = loadStringSubject(ctx, handle, rkey);

	const page = subject.then(async (loaded): Promise<StringPage> => {
		const { did, uri, record } = loaded;
		const ownerHandle = profileIdentifier(loaded.handle, did);
		const contents = await fetchStringContents(event.fetch, loaded);
		const blob = loadStringBlob(record.value, contents, {
			rkey,
			code: event.url.searchParams.has("code")
		});
		const comments = await loadCommentPage(ctx, uri, viewerDid).catch(() => NO_COMMENTS);
		const isOwner = Boolean(viewerDid && viewerDid === did);

		return {
			ownerHandle,
			ownerDid: did,
			rkey,
			uri,
			cid: record.cid,
			string: record.value,
			preview: stringPreview(contents),
			editContents: isOwner && event.url.searchParams.has("edit") ? contents : null,
			blob: event.isDataRequest ? blob : await highlightedInPage(blob),
			comments,
			isOwner
		};
	});

	const subjectUri = orNull(subject.then(({ uri }) => uri));

	return settle(
		{
			page: stream(page),
			initEdit: event.url.searchParams.has("edit"),
			starCount: stream(
				subjectUri.then((uri) =>
					uri
						? count(ctx, "org.tangled.feed.countStars", uri)
								.then((result) => result.distinctAuthors ?? 0)
								.catch(() => 0)
						: 0
				)
			),
			viewerStarRkey: stream(
				subjectUri.then((uri) =>
					uri && viewerDid ? getStarRkey(ctx, viewerDid, uri).catch(() => null) : null
				)
			)
		},
		event
	);
};
