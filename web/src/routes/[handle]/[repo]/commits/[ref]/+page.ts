import { branch, branches, gitTarget, log, requireGit, tags } from "#lib/api/gitclient.ts";
import { toMirrorCommitSummary } from "#lib/api/knotmirror.ts";
import { REF_LIMIT, withAuthorHandles } from "#lib/api/repoIndex.ts";
import { refNamesByCommitHash, toBranchSummary, toTagSummary } from "#lib/api/repo.ts";
import { settle, stream } from "#lib/api/load.ts";
import { LiveDependency } from "#lib/live/keys.ts";
import { discoveredPageCount, offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 60;

export const load: PageLoad = async (event) => {
	event.depends(LiveDependency.refs);
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo).then(requireGit);
	const ref = event.params.ref;

	const page = pageParam(event.url);
	const skip = offsetFor(page, COMMIT_LIMIT);

	const logPromise = repoPromise.then((repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return log(git, { ref, limit: COMMIT_LIMIT, skip });
	});
	const totalPromise = repoPromise
		.then((repo) => branch(gitTarget(parent.publicConfig, repo, event.fetch), ref))
		.then((res) => res.totalCommits)
		.catch(() => 0);

	const commits = logPromise.then((res) =>
		withAuthorHandles(
			res.commits.map(toMirrorCommitSummary),
			parent.publicConfig.bobbinUrl,
			event.fetch
		)
	);
	const pages = Promise.all([logPromise, totalPromise]).then(([res, total]) => {
		const count = res.commits.length;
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
		([commitList, tagRes, branchRes]) =>
			refNamesByCommitHash(
				commitList,
				(tagRes.tags ?? []).map(toTagSummary).filter((t) => t.name !== ref),
				(branchRes.branches ?? [])
					.map((b) => toBranchSummary(b))
					.filter((b) => b.name !== ref)
			)
	);

	return settle({
		ref,
		page,
		pageCount: stream(pages),
		commits: stream(commits),
		totalCommits: stream(totalPromise),
		tagsByCommit: stream(tagsByCommit)
	});
};
