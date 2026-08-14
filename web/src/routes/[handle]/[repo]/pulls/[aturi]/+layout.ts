import { error } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { COMMENT_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import { getPullView, type PullState } from "$lib/api/records";
import { rkeyFromUri } from "$lib/api/uri";
import { renderMarkup, type MarkupContext } from "$lib/markup";
import type { CommentListPage } from "$lib/api/comment";
import type { CommentView } from "$lib/components/comment/comments";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const uri = event.params.aturi;
	if (!uri.startsWith("at://")) error(404, "Pull request not found");

	const repoDid = parent.repo.repoDid;
	if (!repoDid) error(404, "Pull request not found");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const markup: MarkupContext = {
		repo: `${parent.repo.ownerHandle}/${parent.repo.name}`,
		ref: parent.repo.defaultBranch,
		host: event.url.host
	};

	const [pullView, page] = await Promise.all([
		getPullView(ctx, uri).catch(() => null),
		enrich<CommentListPage>(ctx, {
			xrpc: "sh.tangled.feed.listComments",
			params: { subject: uri, order: "asc", limit: 100 },
			enrich: [target(COMMENT_AUTHOR_DOCS, ["items[].uri"])]
		}).catch(() => null)
	]);

	// TODO: fetch versions separately from PR(ticket) itself.
	// const pullView = getTicketView(aturi)
	// const pullVersions = listPullVersions(aturi)

	if (!pullView) error(404, "Pull request not found");
	if (!pullView.versions.length)
		error(404, "This pull request has no ref-based versions to show");

	const body = pullView.body?.text ?? "";
	const bodyHtml = body ? await renderMarkup(body, markup).catch(() => null) : null;

	const comments = await Promise.all(
		(page?.output.items ?? []).map(async (item): Promise<CommentView> => {
			const author = authorOf(page?.data ?? {}, item.uri, COMMENT_AUTHOR_DOCS);
			const body = item.value.body?.text ?? "";
			return {
				uri: item.uri,
				cid: item.cid,
				rkey: rkeyFromUri(item.uri),
				authorDid: author.did,
				authorHandle: author.handle,
				createdAt: item.value.createdAt,
				embed: item.value.embed,
				body,
				bodyHtml: body ? await renderMarkup(body, markup).catch(() => null) : null
			};
		})
	);

	return {
		comments,
		markup,
		sourceRepoDid: pullView.source?.repo?.did ?? repoDid,
		pull: {
			...pullView,
			rkey: rkeyFromUri(pullView.uri),
			state: (pullView.state ?? "open") as PullState,
			body,
			bodyHtml
		}
	};
};
