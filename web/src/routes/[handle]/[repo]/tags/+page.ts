import { gitTarget, requireGit, tags } from "#lib/api/gitclient.ts";
import { REF_LIMIT } from "#lib/api/repoIndex.ts";
import { toTagSummary } from "#lib/api/repo.ts";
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
		return tags(git, REF_LIMIT, cursor);
	});
	const list = results.then((res) => res.tags.map(toTagSummary));
	const pages = results.then((res) => {
		const total = res.total;
		const len = res.tags.length;
		return total > 0
			? pageCount(total, REF_LIMIT)
			: discoveredPageCount(page, len === REF_LIMIT);
	});
	return settle({
		tags: stream(list),
		page,
		pageCount: stream(pages)
	});
};
