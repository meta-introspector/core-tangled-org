import { isRecordKey } from "@atcute/lexicons/syntax";
import { error, isHttpError } from "@sveltejs/kit";
import { createBobbinClient, ClientResponseError, type BobbinContext } from "#lib/api/client.ts";
import { REACTION_AUTHOR_DOCS, TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { enrich, handleOf, miniDocOf, target, type Enriched } from "#lib/api/enrich.ts";
import { INVALID_HANDLE, type MiniDoc } from "#lib/api/identity.ts";
import { loadSubjectLabels, NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
import type { ReactionListPage, ReactionRecord } from "#lib/api/reaction.ts";
import { moderationTargets, subjectModeration } from "#lib/api/moderationLabels.ts";
import { TICKET_COLLECTION } from "#lib/api/ticket.ts";
import type { RecordView, TicketViewDetailed } from "#lib/api/records.ts";
import { authorDidOf, rkeyFromUri } from "#lib/api/uri.ts";
import { httpStatusFor, settle, stream } from "#lib/api/load.ts";
import { renderMarkup } from "#lib/markup/render.ts";
import { summarize } from "#lib/markup/text.ts";
import type { MarkupContext } from "#lib/markup/paths.ts";
import {
	buildCommentThreads,
	listCommentItems,
	type CommentThread
} from "#lib/components/comment/comments.ts";
import { toThreadInputs } from "#lib/server/comments.ts";
import { buildReactions, type ReactionGroup } from "#lib/components/reaction/reactions.ts";
import type { IssueData } from "#lib/components/repo/issues/IssueThreadView.svelte";
import type { RepoInfo } from "#lib/components/repo/types.ts";
import type { PageServerLoad } from "./$types";

export type { IssueData };

export type IssueThreadResult =
	| {
			kind: "ok";
			issue: IssueData;
			summary: string;
			comments: CommentThread[];
			markup: MarkupContext;
	  }
	| {
			kind: "not-found";
	  }
	| {
			kind: "error";
			message: string;
	  };

const loadThread = async (
	ctx: BobbinContext,
	ticket: Promise<Enriched<TicketViewDetailed> | undefined>,
	repoPromise: Promise<RepoInfo>,
	host: string,
	camo: boolean,
	viewerDid: string | undefined
): Promise<IssueThreadResult> => {
	try {
		const [enriched, resolvedRepo] = await Promise.all([ticket, repoPromise]);
		// a ticket with a target branch is a PR
		if (!enriched || enriched.output.targetBranch) return { kind: "not-found" };
		const record = enriched.output;

		const markupOpts: MarkupContext = {
			repo: `${resolvedRepo.ownerHandle}/${resolvedRepo.name}`,
			ref: "main", // TODO: we don't need ref to render non-git markup
			host,
			camo
		};
		const commentPage = await listCommentItems(ctx, record.uri);

		const body = record.body?.text ?? "";
		const bodyHtml = body ? await renderMarkup(body, markupOpts) : null;
		const commentItems = commentPage.items;

		const subjects = [record.uri, ...commentItems.map((item) => item.uri)];
		const reactionPages = await Promise.all(
			subjects.map((subject) =>
				enrich<ReactionListPage>(ctx, {
					xrpc: "org.tangled.feed.listReactions",
					params: { subject, order: "asc", limit: 100 },
					enrich: [
						target(REACTION_AUTHOR_DOCS, ["items[].uri", "items[].value.x-tngl-editor"])
					]
				}).catch(() => null)
			)
		);
		const reactionsBySubject = new Map<string, RecordView<ReactionRecord>[]>();
		subjects.forEach((subject, i) =>
			reactionsBySubject.set(subject, reactionPages[i]?.output?.items ?? [])
		);

		const reactorDids = new Set<string>();
		for (const items of reactionsBySubject.values()) {
			for (const item of items) reactorDids.add(authorDidOf(item));
		}

		const reactorDoc = (did: string): MiniDoc | undefined => {
			for (const page of reactionPages) {
				const doc = page && miniDocOf(page.data, did, REACTION_AUTHOR_DOCS);
				if (doc) return doc;
			}
			return undefined;
		};
		const reactorHandles = new Map(
			[...reactorDids].map((did) => [did, reactorDoc(did)?.handle ?? INVALID_HANDLE] as const)
		);
		const reactionsFor = (subject: string): ReactionGroup[] =>
			buildReactions(
				reactionsBySubject.get(subject) ?? [],
				viewerDid,
				(did) => reactorHandles.get(did) ?? INVALID_HANDLE
			);

		const threadInputs = await toThreadInputs(
			commentItems,
			commentPage.docs,
			markupOpts,
			(uri) => ({ reactions: reactionsFor(uri) })
		);

		return {
			kind: "ok",
			issue: {
				uri: record.uri,
				cid: record.cid,
				rkey: rkeyFromUri(record.uri),
				title: record.title.text,
				body,
				bodyHtml,
				state: record.state,
				authorDid: record.author.did,
				authorHandle: record.author.handle ?? INVALID_HANDLE,
				createdAt: record.createdAt,
				assignees: (record.assignees ?? []).map((did) => ({
					did,
					handle: handleOf(enriched.data, did, TICKET_AUTHOR_DOCS)
				})),
				reactions: reactionsFor(record.uri),
				moderation: subjectModeration(enriched.data, TICKET_COLLECTION, {
					uri: record.uri,
					author: record.author.did
				})
			},
			summary: summarize(body),
			comments: buildCommentThreads(threadInputs),
			markup: markupOpts
		};
	} catch (cause) {
		if (isHttpError(cause)) throw cause;
		if (
			cause instanceof ClientResponseError &&
			(cause.status === 404 || httpStatusFor(cause) === 404)
		) {
			return { kind: "not-found" };
		}
		const message =
			cause instanceof ClientResponseError
				? (cause.description ?? cause.error)
				: cause instanceof Error
					? cause.message
					: "Could not load issue";
		return { kind: "error", message };
	}
};

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const rkey = event.params.rkey;

	if (!isRecordKey(rkey)) error(404, "Issue not found");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const viewerDid = parent.auth?.did;

	const ticket = Promise.resolve(parent.repo)
		.then((repo) => {
			if (!repo.repoDid) error(500, "Repository has no DID");
			return enrich<TicketViewDetailed>(ctx, {
				xrpc: "org.tangled.track.getTicketView",
				params: { uri: `at://${repo.repoDid}/${TICKET_COLLECTION}/${rkey}` },
				enrich: [
					target(TICKET_AUTHOR_DOCS, ["assignees[]"]),
					...moderationTargets(TICKET_COLLECTION, {
						records: ["uri"],
						authors: ["author.did"]
					})
				]
			});
		})
		.catch((cause: unknown) => {
			if (
				cause instanceof ClientResponseError &&
				(cause.status === 404 || httpStatusFor(cause) === 404)
			) {
				return undefined;
			}
			throw cause;
		});

	const page = loadThread(
		ctx,
		ticket,
		Promise.resolve(parent.repo),
		event.url.host,
		parent.publicConfig.camoEnabled,
		viewerDid
	);
	const labels = Promise.all([parent.repo, ticket])
		.then(([repo, record]) =>
			repo.repoDid
				? loadSubjectLabels(ctx, repo.repoDid, record?.output.tangledLabels ?? [])
				: NO_SUBJECT_LABELS
		)
		.catch(() => NO_SUBJECT_LABELS);

	if (!event.isDataRequest) {
		const resolved = await page;
		if (resolved.kind === "not-found") error(404, "Issue not found");
		if (resolved.kind === "error") error(500, resolved.message);
		return settle({ page: resolved, labels: stream(labels) }, event);
	}

	return settle({ page: stream(page), labels: stream(labels) }, event);
};
