import { error } from "@sveltejs/kit";
import { gitTarget, log, requireGit } from "#lib/api/gitclient.ts";
import { settle, stream } from "#lib/api/load.ts";
import { withAuthorHandles } from "#lib/api/repoIndex.ts";
import { toMirrorCommitSummary } from "#lib/api/knotmirror.ts";
import { discoveredPageCount, offsetFor, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

const COMMIT_LIMIT = 50;

export const load: PageLoad = async (event) => {
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();
	const ref = event.params.ref;
	const path = event.params.path;

	const page = pageParam(event.url);

	// one commit past the page tells whether there is a next one
	const logPromise = Promise.resolve(parent.repo).then((repo) => {
		requireGit(repo);
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		return log(git, {
			ref,
			path,
			limit: COMMIT_LIMIT + 1,
			skip: offsetFor(page, COMMIT_LIMIT)
		});
	});

	const commits = logPromise.then((res) =>
		withAuthorHandles(
			res.commits.slice(0, COMMIT_LIMIT).map(toMirrorCommitSummary),
			parent.publicConfig.bobbinUrl,
			event.fetch
		)
	);
	const pages = logPromise.then((res) =>
		discoveredPageCount(page, res.commits.length > COMMIT_LIMIT)
	);

	return settle({
		ref,
		path,
		page,
		commits: stream(commits),
		pageCount: stream(pages)
	});
};
