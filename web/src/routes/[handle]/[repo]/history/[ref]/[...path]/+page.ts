import { error } from "@sveltejs/kit";
import { gitTarget, log, requireGit } from "#lib/api/gitclient.ts";
import { authorsOf, mockFileHistory } from "#lib/api/fileHistory.ts";
import { settle, stream } from "#lib/api/load.ts";
import { withAuthorHandles } from "#lib/api/repoIndex.ts";
import { toMirrorCommitSummary } from "#lib/api/knotmirror.ts";
import { pageCount, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 50;
// enough of the real log to collect the repo's authors for the mock
const AUTHOR_SAMPLE = 20;

export const load: PageLoad = async (event) => {
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();
	const ref = event.params.ref;
	const path = event.params.path;

	const page = pageParam(event.url);

	// MOCK: the knot ignores log's `path`, so the history is invented from the
	// repo's own authors. see $lib/api/fileHistory
	const historyPromise = Promise.resolve(parent.repo).then(async (repo) => {
		requireGit(repo);
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		const sampled = await log(git, { ref, limit: AUTHOR_SAMPLE })
			.then((res) =>
				withAuthorHandles(
					res.commits.map(toMirrorCommitSummary),
					parent.publicConfig.bobbinUrl,
					event.fetch
				)
			)
			.catch(() => []);
		return mockFileHistory(repo.uri, path, authorsOf(sampled));
	});

	const pages = historyPromise.then((history) => pageCount(history.length, COMMIT_LIMIT));
	const commits = Promise.all([historyPromise, pages]).then(([history, count]) => {
		const shown = Math.min(page, count);
		return history.slice((shown - 1) * COMMIT_LIMIT, shown * COMMIT_LIMIT);
	});

	return settle({
		ref,
		path,
		page,
		commits: stream(commits),
		pageCount: stream(pages)
	});
};
