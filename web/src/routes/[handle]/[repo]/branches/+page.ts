import { branches, gitTarget } from "$lib/api/gitclient";
import { REF_LIMIT } from "$lib/api/repoIndex";
import { sortBranches, toBranchSummary } from "$lib/api/repo";
import { settle, stream } from "$lib/api/load";
import { discoveredPageCount, offsetFor, pageCount, pageParam } from "$lib/pagination";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const page = pageParam(event.url);
	const offset = offsetFor(page, REF_LIMIT);
	const cursor = offset !== undefined ? String(offset) : undefined;
	const results = repoPromise.then((repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return branches(git, REF_LIMIT, cursor);
	});
	const list = results.then((res) => sortBranches((res.branches ?? []).map(toBranchSummary)));
	const pages = results.then((res) => {
		const total = res.total ?? 0;
		const len = res.branches?.length ?? 0;
		return total > 0
			? pageCount(total, REF_LIMIT)
			: discoveredPageCount(page, len === REF_LIMIT);
	});
	return settle({
		branches: stream(list),
		page,
		pageCount: stream(pages)
	});
};
