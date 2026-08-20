import { branches, gitTarget } from "$lib/api/gitclient";
import { REF_LIMIT } from "$lib/api/repoIndex";
import { sortBranches, toBranchSummary } from "$lib/api/repo";
import { stream } from "$lib/api/load";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const rawPage = event.url.searchParams.get("page") ?? "";
	const parsed = /^\d+$/.test(rawPage) ? Number(rawPage) : 1;
	const page = parsed >= 1 ? parsed : 1;
	const cursor = page > 1 ? String((page - 1) * REF_LIMIT) : undefined;
	const results = repoPromise.then((repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return branches(git, REF_LIMIT, cursor);
	});
	const list = results.then((res) => sortBranches((res.branches ?? []).map(toBranchSummary)));
	const pageCount = results.then((res) => {
		const total = res.total ?? 0;
		const len = res.branches?.length ?? 0;
		return total > 0 ? Math.ceil(total / REF_LIMIT) : page + (len === REF_LIMIT ? 1 : 0);
	});
	return {
		branches: stream(list),
		page,
		pageCount: stream(pageCount)
	};
};
