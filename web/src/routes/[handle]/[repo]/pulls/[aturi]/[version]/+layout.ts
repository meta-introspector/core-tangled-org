import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { listLog } from "$lib/api/gitmirror";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "$lib/api/pullRoute";
import { countCommentsByCommit } from "$lib/components/comment/comments";
import type { Did } from "@atcute/lexicons/syntax";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const { pull, sourceRepoDid } = parent;

	const route = event.params.version.includes("..")
		? parseInterdiffRoute(pull.versions, event.params.version)
		: parseDiffRoute(pull.versions, event.params.version);
	if (isRedirect(route)) {
		const { handle, repo, aturi } = event.params;
		redirect(307, `/${handle}/${repo}/pulls/${aturi}/latest`);
	}

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	// TODO: bobbin should hydrate the commit list with backlinked comment counts
	const version = pull.versions[route.version];
	const commits = version ? await listLog(ctx, sourceRepoDid as Did, version) : [];
	const commentCounts = countCommentsByCommit(parent.comments);

	return {
		commits: commits.map((commit) => ({
			...commit,
			commentCount: commentCounts.get(commit.hash) ?? 0
		}))
	};
};
