import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { enrich, handleOf, TYPE_MINIDOC } from "$lib/api/enrich";
import { gitTarget } from "$lib/api/gitclient";
import { prepareDiff, prepareInterdiff, type PullPageDeps } from "$lib/api/pullPage";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "$lib/api/pullRoute";
import {
	getPullView,
	type CommentListPage,
	type CommentRecord,
	type PullState,
	type RecordView
} from "$lib/api/records";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import { renderMarkup } from "$lib/markup";
import type { Did } from "@atcute/lexicons/syntax";
import type { CommentView } from "$lib/components/comment/comments";
import type { DiffStyle } from "$lib/components/repo/pierre";
import type { MarkupContext } from "$lib/markup/paths";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const uri = event.params.aturi;

	if (!uri.startsWith("at://")) error(404, "Pull request not found");

	const repoDid = parent.repo.repoDid;
	if (!repoDid) error(404, "Pull request not found");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const viewerDid = parent.auth?.did;

	const [pull, commentPage] = await Promise.all([
		getPullView(ctx, uri).catch(() => null),
		enrich<CommentListPage>(ctx, {
			xrpc: "sh.tangled.feed.listComments",
			params: { subject: uri, order: "asc", limit: 100 },
			enrich: [
				{
					source: "sh.tangled.feed.comment:.repo",
					type: TYPE_MINIDOC,
					targets: ["items[].uri"]
				}
			]
		}).catch(() => null)
	]);
	if (!pull) error(404, "Pull request not found");
	if (!pull.versions.length) error(404, "This pull request has no ref-based versions to show");

	const markup: MarkupContext = {
		repo: `${parent.repo.ownerHandle}/${parent.repo.name}`,
		ref: parent.repo.defaultBranch,
		host: event.url.host
	};

	const toCommentView = async (item: RecordView<CommentRecord>): Promise<CommentView> => {
		const authorDid = didFromUri(item.uri);
		const body = item.value.body?.text ?? "";
		return {
			uri: item.uri,
			cid: item.cid,
			rkey: rkeyFromUri(item.uri),
			authorDid,
			authorHandle: handleOf(
				commentPage?.data ?? {},
				authorDid,
				"sh.tangled.feed.comment:.repo"
			),
			createdAt: item.value.createdAt,
			body,
			bodyHtml: body ? await renderMarkup(body, markup).catch(() => null) : null
		};
	};

	const versions = pull.versions.map((version) => {
		const comments: CommentView[] = [];
		return { ...version, comments };
	});
	for (const item of commentPage?.output.items ?? []) {
		const round = Math.min(item.value.pullRoundIdx ?? 0, versions.length - 1);
		versions[round].comments.push(await toCommentView(item));
	}

	const body = pull.body?.text ?? "";
	const bodyHtml = body ? await renderMarkup(body, markup).catch(() => null) : null;

	const route = event.params.version.includes("..")
		? parseInterdiffRoute(pull.versions, event.params.version, event.params.range)
		: parseDiffRoute(pull.versions, event.params.version, event.params.range);
	if (isRedirect(route)) {
		// an invalid version falls back to the newest one. an invalid range drops only itself
		const target = route.redirect === "latest" ? "latest" : event.params.version;
		redirect(307, `/${event.params.handle}/${event.params.repo}/pulls/${uri}/${target}`);
	}

	const diffStyle: DiffStyle =
		event.url.searchParams.get("diff") === "split" ? "split" : "unified";
	const deps: PullPageDeps = {
		ctx,
		git: gitTarget(parent.publicConfig, parent.repo, event.fetch),
		// SAFETY: repoDid is the repo record's own did, minted and served by bobbin.
		repo: repoDid as Did,
		diffStyle
	};

	const prepared =
		route.mode === "diff"
			? await prepareDiff(deps, route, pull.versions[route.version])
			: await prepareInterdiff(deps, route);

	const sourceRepoDid = pull.source?.repo?.did ?? repoDid;

	const actions = {
		isAuthor: Boolean(viewerDid) && viewerDid === didFromUri(pull.uri)
	};

	return {
		...prepared,
		diffStyle,
		actions,
		sourceRepoDid,
		pull: {
			...pull,
			rkey: rkeyFromUri(pull.uri),
			// SAFETY: the pull lexicon enumerates exactly the states PullState lists.
			state: (pull.state ?? "open") as PullState,
			body,
			bodyHtml,
			versions
		},
		view: route,
		uri,
		markup
	};
};
