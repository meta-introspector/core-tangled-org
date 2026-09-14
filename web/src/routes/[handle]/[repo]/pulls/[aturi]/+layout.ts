import { browser } from "$app/environment";
import { isResourceUri } from "@atcute/lexicons/syntax";
import { error } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { COMMENT_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import { loadSubjectLabels, NO_SUBJECT_LABELS } from "$lib/api/labels";
import { getPullView, type PullState } from "$lib/api/records";
import { rkeyFromUri } from "$lib/api/uri";
import { settle, stream } from "$lib/api/load";
import { renderMarkup, type MarkupContext } from "$lib/markup";
import type { CommentListPage } from "$lib/api/comment";
import type { CommentView } from "$lib/components/comment/comments";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const uri = event.params.aturi;
	if (!isResourceUri(uri)) error(404, "Pull request not found");

	const pullPage = (async () => {
		const repo = await parent.repo;
		const defaultBranch = await repo.defaultBranch;
		const repoDid = repo.repoDid;
		if (!repoDid) error(404, "Pull request not found");

		const ctx = createBobbinClient({
			serviceUrl: parent.publicConfig.bobbinUrl,
			fetch: event.fetch
		});

		const markup: MarkupContext = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: defaultBranch,
			host: event.url.host,
			camo: parent.publicConfig.camoEnabled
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

		const body = pullView.body?.text ?? "";
		const bodyHtml = body ? await renderMarkup(body, markup).catch(() => null) : null;

		const comments = await Promise.all(
			(page?.output.items ?? []).map(async (item): Promise<CommentView> => {
				const author = authorOf(page?.data ?? {}, item.uri, COMMENT_AUTHOR_DOCS);
				const body = item.body?.text ?? "";
				return {
					uri: item.uri,
					cid: item.cid,
					rkey: rkeyFromUri(item.uri),
					authorDid: author.did,
					authorHandle: author.handle,
					createdAt: item.createdAt,
					embed: item.embed,
					body,
					bodyHtml: body ? await renderMarkup(body, markup).catch(() => null) : null
				};
			})
		);

		return {
			repo,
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
	})();

	// preserve SSR status handling while client navigation paints its skeleton
	if (!browser) await pullPage;

	const labels = Promise.resolve(parent.repo).then((repo) =>
		loadSubjectLabels(
			createBobbinClient({ serviceUrl: parent.publicConfig.bobbinUrl, fetch: event.fetch }),
			repo,
			uri
		).catch(() => NO_SUBJECT_LABELS)
	);

	return settle({ pullPage: stream(pullPage), labels: stream(labels) });
};
