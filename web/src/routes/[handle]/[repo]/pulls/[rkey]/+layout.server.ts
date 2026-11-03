import { isRecordKey, type Did } from "@atcute/lexicons/syntax";
import { error } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { REACTION_AUTHOR_DOCS, REPO_VIEW } from "#lib/api/descriptors.ts";
import { enrich, miniDocOf, repoViewOf, target } from "#lib/api/enrich.ts";
import { INVALID_HANDLE, profileIdentifier } from "#lib/api/identity.ts";
import { loadSubjectLabels, NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
import { loadDiffStat } from "#lib/api/repoDiff.ts";
import { getTicketView, type PatchRecord, type RecordList } from "#lib/api/records.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import {
	DISCUSSION_WIDTH_COOKIE,
	parseDiscussionWidth
} from "#lib/components/repo/pulls/discussionWidth.ts";
import { early, httpStatusFor, settle, stream, toHttpError } from "#lib/api/load.ts";
import type { MarkupContext } from "#lib/markup/index.ts";
import { renderMarkup } from "#lib/markup/render.ts";
import { summarize } from "#lib/markup/text.ts";
import type { CommentListPage } from "#lib/api/comment.ts";
import type { ReactionListPage } from "#lib/api/reaction.ts";
import { buildReactions, type ReactionGroup } from "#lib/components/reaction/reactions.ts";
import {
	COMMENT_ENRICH,
	commentModerationOf,
	commentAuthorOf,
	type CommentView
} from "#lib/components/comment/comments.ts";
import type { LayoutServerLoad } from "./$types";

const OG_STAT_TIMEOUT_MS = 1_500;

export const load: LayoutServerLoad = async (event) => {
	const parent = await event.parent();
	const rkey = event.params.rkey;
	if (!isRecordKey(rkey)) error(404, "Pull request not found");
	// a resubmit reruns just this pull, not the whole repo above it
	event.depends(`tangled:pull:${rkey}`);

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const loaded = (async () => {
		const repo = await parent.repo;
		const repoDid = repo.repoDid;
		if (!repoDid) error(404, "Pull request not found");
		const uri = `at://${repoDid}/org.tangled.track.ticket/${rkey}`;

		const markup: MarkupContext = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: "main", // TODO: we don't need ref to render non-git markup
			host: event.url.host,
			camo: parent.publicConfig.camoEnabled
		};

		const reactionsOf = (subject: string): Promise<ReactionGroup[]> =>
			enrich<ReactionListPage>(ctx, {
				xrpc: "org.tangled.feed.listReactions",
				params: { subject, order: "asc", limit: 100 },
				enrich: [
					target(REACTION_AUTHOR_DOCS, ["items[].uri", "items[].value.x-tngl-editor"])
				]
			})
				.then((page) =>
					buildReactions(
						page.output.items,
						parent.auth?.did,
						(did) =>
							miniDocOf(page.data, did, REACTION_AUTHOR_DOCS)?.handle ??
							INVALID_HANDLE
					)
				)
				.catch(() => []);

		const [ticket, patchPage, page, reactions] = await Promise.all([
			getTicketView(ctx, uri).catch((cause) =>
				httpStatusFor(cause) === 404
					? null
					: toHttpError(cause, "Could not load pull request")
			),
			enrich<RecordList<PatchRecord>>(ctx, {
				xrpc: "org.tangled.temp.review.listPatches",
				params: { ticket: uri, order: "asc", limit: 500 },
				enrich: [target(REPO_VIEW, ["items[].value.source.repo"])]
			}).catch(() => null),
			enrich<CommentListPage>(ctx, {
				xrpc: "org.tangled.feed.listComments",
				params: { subject: uri, order: "asc", limit: 100 },
				enrich: COMMENT_ENRICH
			}).catch(() => null),
			reactionsOf(uri)
		]);

		const patches = patchPage?.output ?? null;
		const source = patches?.items.at(-1)?.value.source;
		const fork =
			patchPage && source && source.repo !== repoDid
				? repoViewOf(patchPage.data, source.repo, REPO_VIEW)
				: undefined;

		// a ticket without a target branch is an issue
		// TODO: redirect to issue page
		if (!ticket?.targetBranch) error(404, "Pull request not found");

		const body = ticket.body?.text ?? "";
		const bodyHtml = body ? await renderMarkup(body, markup).catch(() => null) : null;

		const comments = await Promise.all(
			(page?.output.items ?? []).map(async (item): Promise<CommentView> => {
				const author = commentAuthorOf(page?.data ?? {}, item);
				const body = item.body?.text ?? "";
				const [bodyHtml, reactions] = await Promise.all([
					body ? renderMarkup(body, markup).catch(() => null) : null,
					reactionsOf(item.uri)
				]);
				return {
					uri: item.uri,
					cid: item.cid,
					rkey: rkeyFromUri(item.uri),
					authorDid: author.did,
					authorHandle: author.handle,
					moderation: commentModerationOf(page?.data ?? {}, item),
					createdAt: item.createdAt,
					embed: item.embed,
					body,
					bodyHtml,
					reactions
				};
			})
		);

		return {
			repoDid,
			tangledLabels: ticket.tangledLabels ?? [],
			pullPage: {
				comments,
				// TODO: set `comments: null` instead of extra flags
				commentsFailed: page === null,
				versionsFailed: patches === null,
				markup,
				pull: {
					uri: ticket.uri,
					cid: ticket.cid,
					rkey: rkeyFromUri(ticket.uri),
					title: ticket.title.text,
					state: ticket.state,
					author: ticket.author,
					createdAt: ticket.createdAt,
					targetBranch: ticket.targetBranch,
					source,
					sourceFork:
						fork &&
						`${profileIdentifier(fork.owner.handle, fork.owner.did)}/${fork.slug}`,
					// merging takes the patch uri, so each version keeps its own
					versions: (patches?.items ?? []).map(({ uri, value }) => ({
						uri,
						base: value.base.oid,
						head: value.head.oid,
						repo: value.source?.repo,
						createdAt: value.createdAt
					})),
					body,
					bodyHtml,
					summary: summarize(body),
					reactions
				}
			}
		};
	})();

	const pullPage = stream(loaded.then(({ pullPage }) => pullPage));

	// preserve SSR status handling while client navigation paints its skeleton
	await early(event, pullPage);

	const labels = loaded
		.then(({ repoDid, tangledLabels }) => loadSubjectLabels(ctx, repoDid, tangledLabels))
		.catch(() => NO_SUBJECT_LABELS);

	// the og card describes the latest round, and only a full page load renders it for crawlers
	const ogStat = event.isDataRequest
		? undefined
		: stream(
				loaded.then(({ repoDid, pullPage }) => {
					const latest = pullPage.pull.versions.at(-1);
					if (!latest) return undefined;
					return loadDiffStat(
						parent.publicConfig,
						repoDid as Did,
						latest,
						event.fetch,
						OG_STAT_TIMEOUT_MS
					);
				})
			);

	return settle(
		{
			pullPage,
			labels: stream(labels),
			ogStat,
			discussionWidth: parseDiscussionWidth(event.cookies.get(DISCUSSION_WIDTH_COOKIE))
		},
		event
	);
};
