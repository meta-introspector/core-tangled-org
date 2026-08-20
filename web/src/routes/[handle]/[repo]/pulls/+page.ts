import { cached } from "$lib/api/cache";
import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { PULL_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import type { PullListPage, PullState } from "$lib/api/records";
import { stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import type { PullSummary } from "$lib/components/repo/types";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const raw = event.url.searchParams.get("state");
	const state: PullState = raw === "closed" || raw === "merged" ? raw : "open";
	const cursor = event.url.searchParams.get("cursor");
	const viewerDid = parent.auth?.did;
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	// returned unawaited so the page can paint its skeleton, ssr still waits for them
	const pulls = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return [] as PullSummary[];
		return cached(`pulls:${viewerDid}:${repoDid}:${state}:${cursor ?? ""}`, 30_000, () =>
			enrich<PullListPage>(ctx, {
				xrpc: "sh.tangled.repo.listPulls",
				params: { subject: repoDid, status: state },
				enrich: [target(PULL_AUTHOR_DOCS, ["items[].uri"])]
			}).then((page) =>
				page.output.items.map((item): PullSummary => {
					const author = authorOf(page.data, item.uri, PULL_AUTHOR_DOCS);
					return {
						uri: item.uri,
						rkey: rkeyFromUri(item.uri),
						title: item.value.title,
						state:
							item.state === "closed" || item.state === "merged"
								? item.state
								: "open",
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
		return cached(`countPulls:${repoDid}:closed`, 30_000, () =>
			count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "closed" })
		)
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	const mergedCount = repo.then(async (r) => {
		const repoDid = r.repoDid;
		if (!repoDid) return 0;
		return cached(`countPulls:${repoDid}:merged`, 30_000, () =>
			count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "merged" })
		)
			.then((c) => c?.count ?? 0)
			.catch(() => 0);
	});

	return {
		state,
		pulls: stream(pulls),
		openCount: stream(Promise.resolve(parent.counts).then((c) => c.pulls)),
		closedCount: stream(closedCount),
		mergedCount: stream(mergedCount)
	};
};
