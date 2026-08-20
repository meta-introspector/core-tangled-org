import { cached } from "$lib/api/cache";
import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { ISSUE_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import type { IssueListPage } from "$lib/api/issue";
import { stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import type { IssueSummary } from "$lib/components/repo/types";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const state = event.url.searchParams.get("state") === "closed" ? "closed" : "open";
	const cursor = event.url.searchParams.get("cursor");
	const viewerDid = parent.auth?.did;
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	// returned unawaited so the page can paint its skeleton, ssr still waits for them
	const issues = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return [] as IssueSummary[];
		return cached(`issues:${viewerDid}:${repoDid}:${state}:${cursor ?? ""}`, 30_000, () =>
			enrich<IssueListPage>(ctx, {
				xrpc: "sh.tangled.repo.listIssues",
				params: { subject: repoDid, state },
				enrich: [target(ISSUE_AUTHOR_DOCS, ["items[].uri"])]
			}).then((page) =>
				page.output.items.map((item): IssueSummary => {
					const author = authorOf(page.data, item.uri, ISSUE_AUTHOR_DOCS);
					return {
						uri: item.uri,
						rkey: rkeyFromUri(item.uri),
						title: item.value.title,
						state: item.state === "closed" ? "closed" : "open",
						authorDid: author.did,
						authorHandle: author.handle,
						createdAt: item.value.createdAt,
						commentCount: item.commentCount
					};
				})
			)
		);
	});

	// the layout only knows the open count, the closed tab needs its own
	const closedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return cached(`countIssues:${repoDid}:closed`, 30_000, () =>
			count(ctx, "sh.tangled.repo.countIssues", repoDid, { state: "closed" })
		)
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	return {
		state: state as "open" | "closed",
		issues: stream(issues),
		openCount: stream(Promise.resolve(parent.counts).then((c) => c.issues)),
		closedCount: stream(closedCount)
	};
};
