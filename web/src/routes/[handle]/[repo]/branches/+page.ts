import { branches, gitTarget, requireGit } from "#lib/api/gitclient.ts";
import { REF_LIMIT } from "#lib/api/repoIndex.ts";
import { branchSummaries } from "#lib/api/repo.ts";
import { settle, stream } from "#lib/api/load.ts";
import { discoveredPageCount, offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo).then(requireGit);
	const page = pageParam(event.url);
	const offset = offsetFor(page, REF_LIMIT);
	const cursor = offset !== undefined ? String(offset) : undefined;
	const results = repoPromise.then((repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return branches(git, REF_LIMIT, cursor);
	});
	const list = results.then((res) => branchSummaries(res));
	const pages = results.then((res) => {
		const total = res.total;
		const len = res.branches.length;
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
