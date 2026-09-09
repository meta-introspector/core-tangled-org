import { browser } from "$app/environment";
import { error, isHttpError } from "@sveltejs/kit";
import { createBobbinClient, ClientResponseError, type BobbinContext } from "$lib/api/client";
import { COMMENT_AUTHOR_DOCS, ISSUE_AUTHOR_DOCS, REACTION_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, miniDocOf, target } from "$lib/api/enrich";
import { INVALID_HANDLE, type MiniDoc } from "$lib/api/identity";
import { listIssueStates, type IssueRecord } from "$lib/api/issue";
import type { CommentListPage } from "$lib/api/comment";
import type { ReactionListPage, ReactionRecord } from "$lib/api/reaction";
import type { RecordView } from "$lib/api/records";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import { httpStatusFor, stream } from "$lib/api/load";
import { renderMarkup } from "$lib/markup";
import type { MarkupContext } from "$lib/markup/paths";
import {
	buildCommentThreads,
	type CommentThread,
	type ThreadInput
} from "$lib/components/comment/comments";
import { buildReactions, type ReactionGroup } from "$lib/components/reaction/reactions";
import type { IssueData } from "$lib/components/repo/issues/IssueThreadView.svelte";
import type { RepoInfo } from "$lib/components/repo/types";
import type { PageLoad } from "./$types";

export type { IssueData };

export type IssueThreadResult =
	| {
			kind: "ok";
			issue: IssueData;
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
	uri: string,
	repoPromise: Promise<RepoInfo>,
	host: string,
	viewerDid: string | undefined
): Promise<IssueThreadResult> => {
	try {
		const issuePromise = enrich<RecordView<IssueRecord>>(ctx, {
			xrpc: "sh.tangled.repo.getIssue",
			params: { issue: uri },
			enrich: [target(ISSUE_AUTHOR_DOCS, ["uri"])]
		}).catch((cause: unknown) => {
			if (
				cause instanceof ClientResponseError &&
				(cause.status === 404 || httpStatusFor(cause) === 404)
			) {
				return null;
			}
			throw cause;
		});

		const [issuePage, resolvedRepo] = await Promise.all([issuePromise, repoPromise]);
		if (!issuePage) return { kind: "not-found" };

		const ref = (await resolvedRepo.defaultBranch) ?? "main";
		const markupOpts: MarkupContext = {
			repo: `${resolvedRepo.ownerHandle}/${resolvedRepo.name}`,
			ref,
			host
		};
		const record = issuePage.output;
		const author = authorOf(issuePage.data, record.uri, ISSUE_AUTHOR_DOCS);

		const [states, comments] = await Promise.all([
			listIssueStates(ctx, record.uri, { limit: 1, order: "desc" }).catch(() => null),
			enrich<CommentListPage>(ctx, {
				xrpc: "sh.tangled.feed.listComments",
				params: { subject: record.uri, order: "asc", limit: 100 },
				enrich: [target(COMMENT_AUTHOR_DOCS, ["items[].uri"])]
			}).catch(() => null)
		]);

		const latest = states?.items?.[0]?.value?.state;
		const state = latest?.endsWith(".closed") ? ("closed" as const) : ("open" as const);
		const body = record.value.body ?? "";
		const bodyHtml = body ? await renderMarkup(body, markupOpts) : null;
		const commentItems = comments?.output?.items ?? [];

		const subjects = [record.uri, ...commentItems.map((item) => item.uri)];
		const reactionPages = await Promise.all(
			subjects.map((subject) =>
				enrich<ReactionListPage>(ctx, {
					xrpc: "sh.tangled.feed.listReactions",
					params: { subject, order: "asc", limit: 100 },
					enrich: [target(REACTION_AUTHOR_DOCS, ["items[].uri"])]
				}).catch(() => null)
			)
		);
		const reactionsBySubject = new Map<string, RecordView<ReactionRecord>[]>();
		subjects.forEach((subject, i) =>
			reactionsBySubject.set(subject, reactionPages[i]?.output?.items ?? [])
		);

		const reactorDids = new Set<string>();
		for (const items of reactionsBySubject.values()) {
			for (const item of items) reactorDids.add(didFromUri(item.uri));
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

		const threadInputs: ThreadInput[] = await Promise.all(
			commentItems.map(async (item): Promise<ThreadInput> => {
				const commentAuthor = authorOf(comments?.data ?? {}, item.uri, COMMENT_AUTHOR_DOCS);
				const commentBody = item.value.body?.text ?? "";
				const commentBodyHtml = commentBody
					? await renderMarkup(commentBody, markupOpts)
					: null;
				return {
					comment: {
						uri: item.uri,
						cid: item.cid,
						rkey: rkeyFromUri(item.uri),
						authorDid: commentAuthor.did,
						authorHandle: commentAuthor.handle ?? INVALID_HANDLE,
						createdAt: item.value.createdAt,
						body: commentBody,
						bodyHtml: commentBodyHtml,
						reactions: reactionsFor(item.uri)
					},
					replyTo: item.value.replyTo?.uri ?? null,
					replyToCid: item.value.replyTo?.cid
				};
			})
		);

		return {
			kind: "ok",
			issue: {
				uri: record.uri,
				cid: record.cid,
				rkey: rkeyFromUri(record.uri),
				title: record.value.title,
				body,
				bodyHtml,
				state,
				authorDid: author.did,
				authorHandle: author.handle ?? INVALID_HANDLE,
				createdAt: record.value.createdAt,
				reactions: reactionsFor(record.uri)
			},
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

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const uri = event.params.aturi;

	if (!uri.startsWith("at://")) error(404, "Issue not found");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const viewerDid = parent.auth?.did;

	const page = loadThread(ctx, uri, Promise.resolve(parent.repo), event.url.host, viewerDid);
	let initialResult: IssueThreadResult | null = null;
	if (!browser) {
		const resolved = await page;
		if (resolved.kind === "not-found") error(404, "Issue not found");
		if (resolved.kind === "error") error(500, resolved.message);
		initialResult = resolved;
	}

	return { page: stream(page), initialResult };
};
