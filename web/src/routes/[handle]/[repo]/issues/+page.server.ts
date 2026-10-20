import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import { moderationTargets, subjectModeration } from "$lib/api/moderationLabels";
import { TICKET_COLLECTION } from "$lib/api/ticket";
import type { IssueListPage } from "$lib/api/issue";
import { settle, stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import { labelsOfTokens, listLabelDefinitions } from "$lib/api/labels";
import type { IssueSummary } from "$lib/components/repo/types";
import { offsetFor, pageCount, pageParam } from "$lib/pagination";
import type { PageServerLoad } from "./$types";

const ISSUE_LIMIT = 30;
const AUTHOR_TARGETS = ["items[].value.x-tngl-editor", "items[].uri"];

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const state = event.url.searchParams.get("state") === "closed" ? "closed" : "open";
	const page = pageParam(event.url);
	const offset = offsetFor(page, ISSUE_LIMIT);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const issuesResult = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return null;
		return enrich<IssueListPage>(ctx, {
			xrpc: "org.tangled.repo.listIssues",
			params: { subject: repoDid, state, limit: ISSUE_LIMIT, offset },
			enrich: [
				target(TICKET_AUTHOR_DOCS, AUTHOR_TARGETS),
				...moderationTargets(TICKET_COLLECTION, {
					records: ["items[].uri"],
					authors: AUTHOR_TARGETS
				})
			]
		});
	});

	const definitions = repo.then((r) =>
		r.repoDid ? listLabelDefinitions(ctx, r.repoDid).catch(() => []) : []
	);

	const issues = Promise.all([issuesResult, repo, definitions]).then(([result, r, defs]) =>
		(result?.output.items ?? []).map((item): IssueSummary => {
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
					`/${r.ownerHandle}/${r.name}/issues`
				),
				moderation: subjectModeration(result!.data, TICKET_COLLECTION, {
					uri: item.uri,
					author: author.did
				})
			};
		})
	);

	const closedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return count(ctx, "org.tangled.repo.countIssues", repoDid, { state: "closed" })
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	const countPromise =
		state === "closed" ? closedCount : Promise.resolve(parent.counts).then((c) => c.issues);
	const pages = issuesResult.then((res) => {
		if (!res) return 1;
		const total = res.output.total;
		if (total != null) return pageCount(total, ISSUE_LIMIT);
		return countPromise.then((c) => pageCount(c, ISSUE_LIMIT));
	});

	return settle(
		{
			state: state as "open" | "closed",
			page,
			pageCount: stream(pages),
			issues: stream(issues),
			openCount: stream(Promise.resolve(parent.counts).then((c) => c.issues)),
			closedCount: stream(closedCount)
		},
		event
	);
};
