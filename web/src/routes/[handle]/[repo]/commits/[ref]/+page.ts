import { branches, gitTarget, log, tags } from "$lib/api/gitclient";
import { REF_LIMIT, withAuthorHandles } from "$lib/api/repoIndex";
import { tagsByCommitHash, toBranchSummary, toCommitSummary, toTagSummary } from "$lib/api/repo";
import { stream } from "$lib/api/load";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 60;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const ref = event.params.ref;

	const rawPage = event.url.searchParams.get("page") ?? "";
	const parsed = /^\d+$/.test(rawPage) ? Number(rawPage) : 1;
	const page = parsed >= 1 ? parsed : 1;
	const cursor = page > 1 ? String((page - 1) * COMMIT_LIMIT) : undefined;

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
	const pageCount = logPromise.then((res) => {
		const total = res.total ?? 0;
		const count = res.commits?.length ?? 0;
		return total > 0
			? Math.ceil(total / COMMIT_LIMIT)
			: page + (count === COMMIT_LIMIT ? 1 : 0);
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
			for (const branch of (branchRes.branches ?? []).map(toBranchSummary)) {
				if (shown.has(branch.hash)) (map[branch.hash] ??= []).push(branch.name);
			}
			return map;
		}
	);

	return {
		ref,
		page,
		pageCount: stream(pageCount),
		commits: stream(commits),
		totalCommits: stream(totalCommits),
		tagsByCommit: stream(tagsByCommit)
	};
};
