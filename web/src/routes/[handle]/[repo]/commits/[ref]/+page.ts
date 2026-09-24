import { branches, gitTarget, log, tags } from "$lib/api/gitclient";
import { REF_LIMIT, withAuthorHandles } from "$lib/api/repoIndex";
import { tagsByCommitHash, toBranchSummary, toCommitSummary, toTagSummary } from "$lib/api/repo";
import { settle, stream } from "$lib/api/load";
import { discoveredPageCount, offsetFor, pageCount, pageParam } from "$lib/pagination";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 60;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const ref = event.params.ref;

	const page = pageParam(event.url);
	const offset = offsetFor(page, COMMIT_LIMIT);
	const cursor = offset !== undefined ? String(offset) : undefined;

	const logPromise = repoPromise.then((repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return log(git, { ref, limit: COMMIT_LIMIT, cursor });
	});

	const commits = logPromise.then((res) =>
		withAuthorHandles(
			(res.commits ?? []).map(toCommitSummary),
			parent.publicConfig.bobbinUrl,
			event.fetch
		)
	);
	const totalCommits = logPromise.then((res) => res.total ?? 0);
	const pages = logPromise.then((res) => {
		const total = res.total ?? 0;
		const count = res.commits?.length ?? 0;
		return total > 0
			? pageCount(total, COMMIT_LIMIT)
			: discoveredPageCount(page, count === COMMIT_LIMIT);
	});

	const tagsPromise = repoPromise
		.then((repo) => {
			const git = gitTarget(parent.publicConfig, repo, event.fetch);
			return tags(git, REF_LIMIT);
		})
		.catch(() => ({ tags: [] }));
	const branchesPromise = repoPromise
		.then((repo) => {
			const git = gitTarget(parent.publicConfig, repo, event.fetch);
			return branches(git, REF_LIMIT);
		})
		.catch(() => ({ branches: [] }));

	const tagsByCommit = Promise.all([commits, tagsPromise, branchesPromise]).then(
		([commitList, tagRes, branchRes]) => {
			const map = tagsByCommitHash(commitList, (tagRes.tags ?? []).map(toTagSummary));
			const shown = new Set(commitList.map((commit) => commit.hash));
			for (const branch of (branchRes.branches ?? []).map((b) => toBranchSummary(b))) {
				if (shown.has(branch.hash)) (map[branch.hash] ??= []).push(branch.name);
			}
			return map;
		}
	);

	return settle({
		ref,
		page,
		pageCount: stream(pages),
		commits: stream(commits),
		totalCommits: stream(totalCommits),
		tagsByCommit: stream(tagsByCommit)
	});
};
