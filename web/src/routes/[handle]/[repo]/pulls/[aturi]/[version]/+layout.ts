import { browser } from "$app/environment";
import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { listLog } from "$lib/api/gitmirror";
import { settle, stream } from "$lib/api/load";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "$lib/api/pullRoute";
import { withAuthorHandles } from "$lib/api/repoIndex";
import { countCommentsByCommit } from "$lib/components/comment/comments";
import type { Did } from "@atcute/lexicons/syntax";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();

	const versionPage = Promise.resolve(parent.pullPage).then(async (pullPage) => {
		const { pull, sourceRepoDid } = pullPage;
		const route = event.params.version.includes("..")
			? parseInterdiffRoute(pull.versions, event.params.version)
			: parseDiffRoute(pull.versions, event.params.version);
		if (isRedirect(route)) {
			const { handle, repo, aturi } = event.params;
			const redirectTo = `/${handle}/${repo}/pulls/${aturi}/latest`;
			if (!browser) redirect(307, redirectTo);
			return { redirectTo };
		}

		const ctx = createBobbinClient({
			serviceUrl: parent.publicConfig.bobbinUrl,
			fetch: event.fetch
		});

		// TODO: bobbin should hydrate the commit list with backlinked comment counts
		const version = pull.versions[route.version];
		const commits = version
			? await withAuthorHandles(
					await listLog(ctx, sourceRepoDid as Did, version, route.mode !== "interdiff"),
					parent.publicConfig.bobbinUrl,
					event.fetch
				)
			: [];
		const commentCounts = countCommentsByCommit(pullPage.comments);

		return {
			...pullPage,
			commits: commits.map((commit) => ({
				...commit,
				commentCount: commentCounts.get(commit.hash) ?? 0
			}))
		};
	});

	if (!browser) await versionPage;

	return settle({ versionPage: stream(versionPage) });
};
