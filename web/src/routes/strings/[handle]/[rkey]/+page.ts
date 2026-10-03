import type { ResourceUri } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "$lib/api/client";
import { loadStringBlob, type RepoBlobView } from "$lib/api/blob";
import { count } from "$lib/api/count";
import { getStarRkey } from "$lib/api/graph";
import { orNull, settle, stream } from "$lib/api/load";
import { type StringRecord } from "$lib/api/records";
import { fetchStringContents, loadStringSubject } from "$lib/api/strings";
import { prerenderFile } from "$lib/components/repo/pierre";
import { loadCommentThreads, type CommentThread } from "$lib/components/comment/comments";
import type { MarkupContext } from "$lib/markup/paths";
import type { PageLoad } from "./$types";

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

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const { handle, rkey } = event.params;
	const viewerDid = parent.auth?.did;
	const markup: MarkupContext = {
		repo: `strings/${handle}`,
		ref: rkey,
		host: event.url.host,
		camo: parent.publicConfig.camoEnabled
	};

	const subject = loadStringSubject(ctx, handle, rkey);

	const page = subject.then(async (loaded): Promise<StringPage> => {
		const { did, handle: ownerHandle, uri, record } = loaded;
		const contents = await fetchStringContents(event.fetch, loaded);
		const [blob, comments] = await Promise.all([
			loadStringBlob(
				record.value,
				contents,
				{ rkey, code: event.url.searchParams.has("code") },
				markup
			),
			loadCommentThreads(ctx, uri, markup)
		]);

		return {
			ownerHandle,
			ownerDid: did,
			rkey,
			uri,
			cid: record.cid,
			string: record.value,
			contents,
			blob: {
				...blob,
				prerenderedHTML:
					blob.defaultView === "code"
						? await prerenderFile(blob.path, blob.contents)
						: undefined
			},
			comments,
			isOwner: Boolean(viewerDid && viewerDid === did)
		};
	});

	const subjectUri = orNull(subject.then(({ uri }) => uri));

	return settle({
		page: stream(page),
		markup,
		initEdit: event.url.searchParams.has("edit"),
		starCount: stream(
			subjectUri.then((uri) =>
				uri
					? count(ctx, "sh.tangled.feed.countStars", uri)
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
	});
};
