import { error } from "@sveltejs/kit";
import { gitTarget, log } from "$lib/api/gitclient";
import { authorsOf, mockFileHistory } from "$lib/api/fileHistory";
import { stream } from "$lib/api/load";
import { withAuthorHandles } from "$lib/api/repoIndex";
import { toCommitSummary } from "$lib/api/repo";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 50;
// enough of the real log to collect the repo's authors for the mock
const AUTHOR_SAMPLE = 20;

export const load: PageLoad = async (event) => {
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();
	const ref = event.params.ref;
	const path = event.params.path;

	const rawPage = event.url.searchParams.get("page") ?? "";
	const parsed = /^\d+$/.test(rawPage) ? Number(rawPage) : 1;
	const page = parsed >= 1 ? parsed : 1;

	// MOCK: the knot ignores log's `path`, so the history is invented from the
	// repo's own authors. see $lib/api/fileHistory
	const historyPromise = Promise.resolve(parent.repo).then(async (repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		const sampled = await log(git, { ref, limit: AUTHOR_SAMPLE })
			.then((res) =>
				withAuthorHandles(
					(res.commits ?? []).map(toCommitSummary),
					parent.publicConfig.bobbinUrl,
					event.fetch
				)
			)
			.catch(() => []);
		return mockFileHistory(repo.uri, path, authorsOf(sampled));
	});

	const pageCount = historyPromise.then((history) =>
		Math.max(Math.ceil(history.length / COMMIT_LIMIT), 1)
	);
	const commits = Promise.all([historyPromise, pageCount]).then(([history, count]) => {
		const shown = Math.min(page, count);
		return history.slice((shown - 1) * COMMIT_LIMIT, shown * COMMIT_LIMIT);
	});

	return {
		ref,
		path,
		page,
		commits: stream(commits),
		pageCount: stream(pageCount)
	};
};
