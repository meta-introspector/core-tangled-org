import { cached } from "$lib/api/cache";
import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { enrich, handleOf, target } from "$lib/api/enrich";
import type { PullListPage, TicketState } from "$lib/api/records";
import { settle, stream } from "$lib/api/load";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { PullSummary } from "$lib/components/repo/types";
import { offsetFor, pageCount, pageParam } from "$lib/pagination";
import type { PageLoad } from "./$types";

const PULL_LIMIT = 30;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const raw = event.url.searchParams.get("state");
	const state: TicketState = raw === "closed" || raw === "completed" ? raw : "open";
	const page = pageParam(event.url);
	const offset = offsetFor(page, PULL_LIMIT);
	const viewerDid = parent.auth?.did;
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const pullsResult = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return null;
		return cached(`pulls:${viewerDid}:${repoDid}:${state}:${page}`, 30_000, () =>
			enrich<PullListPage>(ctx, {
				xrpc: "sh.tangled.repo.listPulls",
				params: { subject: repoDid, status: state, limit: PULL_LIMIT, offset },
				enrich: [target(TICKET_AUTHOR_DOCS, ["items[].value.x-tngl-editor", "items[].uri"])]
			})
		);
	});

	const pulls = pullsResult.then((result) =>
		(result?.output.items ?? []).map((item): PullSummary => {
			// TODO: get the OG author from x-tngl-editor field of OG record
			const authorDid = didFromUri(item.uri);
			return {
				uri: item.uri,
				rkey: rkeyFromUri(item.uri),
				title: item.value.title.text,
				state: item.state,
				authorDid,
				authorHandle: handleOf(result!.data, authorDid, TICKET_AUTHOR_DOCS),
				createdAt: item.value.createdAt,
				commentCount: item.commentCount
			};
		})
	);

	const closedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return cached(`countPulls:${repoDid}:closed`, 30_000, () =>
			count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "closed" })
		)
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	const completedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return cached(`countPulls:${repoDid}:completed`, 30_000, () =>
			count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "completed" })
		)
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	const countPromise =
		state === "open"
			? Promise.resolve(parent.counts).then((c) => c.pulls)
			: state === "completed"
				? completedCount
				: closedCount;
	const pages = pullsResult.then((res) => {
		if (!res) return 1;
		const total = res.output.total;
		if (total != null) return pageCount(total, PULL_LIMIT);
		return countPromise.then((c) => pageCount(c, PULL_LIMIT));
	});

	return settle({
		state,
		page,
		pageCount: stream(pages),
		pulls: stream(pulls),
		openCount: stream(Promise.resolve(parent.counts).then((c) => c.pulls)),
		closedCount: stream(closedCount),
		completedCount: stream(completedCount)
	});
};
