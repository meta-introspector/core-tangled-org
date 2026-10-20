import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import type { PullListPage, TicketState } from "$lib/api/records";
import { settle, stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import { labelsOfTokens, listLabelDefinitions } from "$lib/api/labels";
import type { PullSummary } from "$lib/components/repo/types";
import { offsetFor, pageCount, pageParam } from "$lib/pagination";
import type { PageServerLoad } from "./$types";

const PULL_LIMIT = 30;

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const raw = event.url.searchParams.get("state");
	const state: TicketState = raw === "closed" || raw === "completed" ? raw : "open";
	const page = pageParam(event.url);
	const offset = offsetFor(page, PULL_LIMIT);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const pullsResult = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return null;
		return enrich<PullListPage>(ctx, {
			xrpc: "org.tangled.repo.listPulls",
			params: { subject: repoDid, status: state, limit: PULL_LIMIT, offset },
			enrich: [target(TICKET_AUTHOR_DOCS, ["items[].value.x-tngl-editor", "items[].uri"])]
		});
	});

	const definitions = repo.then((r) =>
		r.repoDid ? listLabelDefinitions(ctx, r.repoDid).catch(() => []) : []
	);

	const pulls = Promise.all([pullsResult, repo, definitions]).then(([result, r, defs]) =>
		(result?.output.items ?? []).map((item): PullSummary => {
			// TODO: get the OG author from x-tngl-editor field of OG record
			const author = authorOf(result!.data, item, TICKET_AUTHOR_DOCS);
			return {
				uri: item.uri,
				rkey: rkeyFromUri(item.uri),
				title: item.value.title.text,
				state: item.state,
				authorDid: author.did,
				authorHandle: author.handle,
				createdAt: item.value.createdAt,
				commentCount: item.commentCount,
				labels: labelsOfTokens(
					defs,
					r.repoDid ?? "",
					item.value.tangledLabels,
					`/${r.ownerHandle}/${r.name}/pulls`
				)
			};
		})
	);

	const closedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return count(ctx, "org.tangled.repo.countPulls", repoDid, { status: "closed" })
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	const completedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return count(ctx, "org.tangled.repo.countPulls", repoDid, { status: "completed" })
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

	return settle(
		{
			state,
			page,
			pageCount: stream(pages),
			pulls: stream(pulls),
			openCount: stream(Promise.resolve(parent.counts).then((c) => c.pulls)),
			closedCount: stream(closedCount),
			completedCount: stream(completedCount)
		},
		event
	);
};
