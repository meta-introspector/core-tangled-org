import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { enrich, handleOf, TYPE_MINIDOC } from "$lib/api/enrich";
import type { PullListPage, PullState } from "$lib/api/records";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { PullSummary } from "$lib/components/repo/types";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const raw = event.url.searchParams.get("state");
	const state: PullState = raw === "closed" || raw === "merged" ? raw : "open";
	const repoDid = parent.repo.repoDid;

	// no repoDid means bobbin never indexed this repo, so there is nothing to list
	if (!repoDid) {
		const pulls: PullSummary[] = [];
		return {
			state,
			pulls,
			openCount: parent.counts.pulls,
			mergedCount: 0,
			closedCount: 0
		};
	}

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const [page, closed, merged] = await Promise.all([
		enrich<PullListPage>(ctx, {
			xrpc: "sh.tangled.repo.listPulls",
			params: { subject: repoDid, status: state },
			enrich: [
				{
					source: "sh.tangled.repo.pull:.repo",
					type: TYPE_MINIDOC,
					targets: ["items[].uri"]
				}
			]
		}),
		// the layout knows only the open count, so the closed tab needs its own count
		count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "closed" }).catch(() => null),
		count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "merged" }).catch(() => null)
	]);

	const pulls: PullSummary[] = page.output.items.map((item): PullSummary => {
		const authorDid = didFromUri(item.uri);
		const authorHandle = handleOf(page.data, authorDid, "sh.tangled.repo.issue:.repo");
		return {
			uri: item.uri,
			rkey: rkeyFromUri(item.uri),
			title: item.value.title,
			state: item.state === "closed" || item.state === "merged" ? item.state : "open",
			authorDid,
			authorHandle,
			createdAt: item.value.createdAt,
			commentCount: item.commentCount
		};
	});

	return {
		state,
		pulls,
		openCount: parent.counts.pulls,
		closedCount: closed?.count ?? 0,
		mergedCount: merged?.count ?? 0
	};
};
