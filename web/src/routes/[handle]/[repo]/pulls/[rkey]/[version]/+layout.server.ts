import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { listLog } from "#lib/api/knotmirror.ts";
import { early, orNull, settle, stream } from "#lib/api/load.ts";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "#lib/api/pullRoute.ts";
import { withAuthorHandles } from "#lib/api/repoIndex.ts";
import { countCommentsByCommit } from "#lib/components/comment/comments.ts";
import { didFromUri } from "#lib/api/uri.ts";
import type { Did } from "@atcute/lexicons/syntax";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = async (event) => {
	const { version: versionParam } = event.params;
	const parent = await event.parent();

	const versionPage = Promise.resolve(parent.pullPage).then(async (pullPage) => {
		const { pull } = pullPage;
		const route = pullPage.versionsFailed
			? parseDiffRoute([], "latest")
			: versionParam.includes("..")
				? parseInterdiffRoute(pull.versions, versionParam)
				: parseDiffRoute(pull.versions, versionParam);
		if (isRedirect(route)) {
			const { handle, repo, rkey } = event.params;
			const redirectTo = `/${handle}/${repo}/pulls/${rkey}/latest`;
			if (!event.isDataRequest) redirect(307, redirectTo);
			return { redirectTo };
		}

		const ctx = createBobbinClient({
			serviceUrl: parent.publicConfig.bobbinUrl,
			fetch: event.fetch
		});

		// TODO: bobbin should hydrate the commit list with backlinked comment counts
		const version = pull.versions[route.version];
		const commits = version
			? await orNull(
					listLog(
						ctx,
						didFromUri(pull.uri) as Did,
						version,
						route.mode !== "interdiff"
					).then((log) =>
						withAuthorHandles(log, parent.publicConfig.bobbinUrl, event.fetch)
					)
				)
			: pullPage.versionsFailed
				? null
				: [];
		const commentCounts = countCommentsByCommit(pullPage.comments);

		return {
			commits: (commits ?? []).map((commit) => ({
				...commit,
				commentCount: commentCounts.get(commit.hash) ?? 0
			})),
			commitsFailed: commits === null
		};
	});

	await early(event, versionPage);

	return settle({ versionPage: stream(versionPage) }, event);
};
