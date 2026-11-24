import { isRecordKey, type Did } from "@atcute/lexicons/syntax";
import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { REACTIONS, REPO_VIEW, TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { enrich, handleOf, repoViewOf, target } from "#lib/api/enrich.ts";
import { profileIdentifier } from "#lib/api/identity.ts";
import { loadSubjectLabels, NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
import { loadTicketEvents } from "#lib/api/ticketEvents.ts";
import { loadDiffStat } from "#lib/api/repoDiff.ts";
import type { PatchRecord, RecordList, TicketViewDetailed } from "#lib/api/records.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import {
	DISCUSSION_WIDTH_COOKIE,
	parseDiscussionWidth
} from "#lib/components/repo/pulls/discussionWidth.ts";
import { cookiePullPanels } from "#lib/components/repo/pulls/pullPanels.ts";
import { early, httpStatusFor, settle, stream, toHttpError } from "#lib/api/load.ts";
import type { MarkupContext } from "#lib/markup/index.ts";
import { summarize } from "#lib/markup/text.ts";
import { loadCommentPage } from "#lib/components/comment/comments.ts";
import { reactionGroupsOf } from "#lib/components/reaction/reactions.ts";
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

	const repo = await parent.repo;
	const repoDid = repo.repoDid;
	if (!repoDid) error(404, "Pull request not found");
	const uri = `at://${repoDid}/org.tangled.track.ticket/${rkey}`;
	// Resolve the ticket type before returning any streamed data.
	const enriched = await enrich<TicketViewDetailed>(ctx, {
		xrpc: "org.tangled.track.getTicketView",
		params: { uri },
		enrich: [target(TICKET_AUTHOR_DOCS, ["assignees[]"]), target(REACTIONS, ["uri"])],
		viewer: parent.auth?.did
	}).catch((cause) =>
		httpStatusFor(cause) === 404 ? null : toHttpError(cause, "Could not load pull request")
	);
	if (!enriched) error(404, "Pull request not found");
	const ticket = enriched.output;
	const targetBranch = ticket.targetBranch;
	if (!targetBranch) {
		redirect(
			307,
			`/${event.params.handle}/${event.params.repo}/issues/${rkey}${event.url.search}`
		);
	}
	const reactions = reactionGroupsOf(enriched.data, uri);
	const assignees = (ticket.assignees ?? []).map((did) => ({
		did,
		handle: handleOf(enriched.data, did, TICKET_AUTHOR_DOCS)
	}));

	const loaded = (async () => {
		const markup: MarkupContext = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: "main", // TODO: we don't need ref to render non-git markup
			host: event.url.host,
			camo: parent.publicConfig.camoEnabled
		};

		const [patchPage, page] = await Promise.all([
			enrich<RecordList<PatchRecord>>(ctx, {
				xrpc: "org.tangled.temp.review.listPatches",
				params: { ticket: uri, order: "asc", limit: 500 },
				enrich: [target(REPO_VIEW, ["items[].value.source.repo"])]
			}).catch(() => null),
			loadCommentPage(ctx, uri, parent.auth?.did).catch(() => null)
		]);
		const patches = patchPage?.output ?? null;
		const source = patches?.items.at(-1)?.value.source;
		const fork =
			patchPage && source && source.repo !== repoDid
				? repoViewOf(patchPage.data, source.repo, REPO_VIEW)
				: undefined;

		return {
			repoDid,
			tangledLabels: ticket.tangledLabels ?? [],
			pullPage: {
				comments: page?.inputs.map(({ comment }) => comment) ?? [],
				commentsCursor: page?.cursor ?? null,
				commentCount: page?.total ?? 0,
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
					assignees,
					createdAt: ticket.createdAt,
					targetBranch,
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
					body: ticket.body?.text ?? "",
					mentions: ticket.body?.mentions,
					summary: summarize(ticket.body?.text ?? ""),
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
	const events = loadTicketEvents(ctx, uri, repoDid, labels, parent.auth?.did).catch(() => []);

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
			events: stream(events),
			ogStat,
			discussionWidth: parseDiscussionWidth(event.cookies.get(DISCUSSION_WIDTH_COOKIE)),
			panels: cookiePullPanels(event.cookies)
		},
		event
	);
};
