import type { ResourceUri } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "#lib/api/client.ts";
import type { RepoBlobView } from "#lib/api/blob.ts";
import { count } from "#lib/api/count.ts";
import { getStarRkey } from "#lib/api/graph.ts";
import { orNull, settle, stream } from "#lib/api/load.ts";
import { type StringRecord } from "#lib/api/records.ts";
import { profileIdentifier } from "#lib/api/identity.ts";
import { fetchStringContents, loadStringSubject } from "#lib/api/strings.ts";
import type { CommentThread } from "#lib/components/comment/comments.ts";
import { loadStringBlob } from "#lib/server/blob.ts";
import { loadCommentThreads } from "#lib/server/comments.ts";
import type { MarkupContext } from "#lib/markup/paths.ts";
import type { PageServerLoad } from "./$types";

export interface StringPage {
	ownerHandle: string;
	ownerDid: string;
	rkey: string;
	uri: ResourceUri;
	cid?: string;
	string: StringRecord;
	contents: string;
	blob: RepoBlobView;
	comments: CommentThread[];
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
	const markup: MarkupContext = {
		// FIXME: this doesn't work.
		repo: `strings/${handle}`,
		ref: rkey, // TODO: we don't need ref to render non-git markup
		host: event.url.host,
		camo: parent.publicConfig.camoEnabled
	};

	const subject = loadStringSubject(ctx, handle, rkey);

	const page = subject.then(async (loaded): Promise<StringPage> => {
		const { did, uri, record } = loaded;
		const ownerHandle = profileIdentifier(loaded.handle, did);
		const contents = await fetchStringContents(event.fetch, loaded);
		const [blob, comments] = await Promise.all([
			loadStringBlob(
				record.value,
				contents,
				{ rkey, code: event.url.searchParams.has("code") },
				markup
			),
			loadCommentThreads(ctx, uri, markup, viewerDid)
		]);

		return {
			ownerHandle,
			ownerDid: did,
			rkey,
			uri,
			cid: record.cid,
			string: record.value,
			contents,
			blob,
			comments,
			isOwner: Boolean(viewerDid && viewerDid === did)
		};
	});

	const subjectUri = orNull(subject.then(({ uri }) => uri));

	return settle(
		{
			page: stream(page),
			markup,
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
