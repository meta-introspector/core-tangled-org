import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { enrich, handleOf, TYPE_MINIDOC } from "$lib/api/enrich";
import type { IssueListPage } from "$lib/api/issue";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { IssueSummary } from "$lib/components/repo/types";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const state: "open" | "closed" =
		event.url.searchParams.get("state") === "closed" ? "closed" : "open";
	const repoDid = parent.repo.repoDid;

	// no repoDid means bobbin never indexed this repo, so there is nothing to list
	if (!repoDid) {
		const issues: IssueSummary[] = [];
		return {
			state,
			issues,
			openCount: parent.counts.issues,
			closedCount: 0
		};
	}

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const [page, closed] = await Promise.all([
		enrich<IssueListPage>(ctx, {
			xrpc: "sh.tangled.repo.listIssues",
			params: { subject: repoDid, state },
			enrich: [
				{
					source: "sh.tangled.repo.issue:.repo",
					type: TYPE_MINIDOC,
					targets: ["items[].uri"]
				}
			]
		}),
		// the layout knows only the open count, so the closed tab needs its own count
		count(ctx, "sh.tangled.repo.countIssues", repoDid, { state: "closed" }).catch(() => null)
	]);

	const issues: IssueSummary[] = page.output.items.map((item): IssueSummary => {
		const authorDid = didFromUri(item.uri);
		const authorHandle = handleOf(page.data, authorDid, "sh.tangled.repo.issue:.repo");
		return {
			uri: item.uri,
			rkey: rkeyFromUri(item.uri),
			title: item.value.title,
			state: item.state === "closed" ? "closed" : "open",
			authorDid,
			authorHandle,
			createdAt: item.value.createdAt,
			commentCount: item.commentCount
		};
	});

	return {
		state,
		issues,
		openCount: parent.counts.issues,
		closedCount: closed?.count ?? 0
	};
};
