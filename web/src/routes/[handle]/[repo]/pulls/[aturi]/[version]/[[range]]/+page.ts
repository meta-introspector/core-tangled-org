import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { listLog } from "$lib/api/gitmirror";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "$lib/api/pullRoute";
import { countCommentsByCommit } from "$lib/components/comment/comments";
import type { Did } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const uri = event.params.aturi;
	const { pull, sourceRepoDid } = parent;

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const route = event.params.version.includes("..")
		? parseInterdiffRoute(pull.versions, event.params.version, event.params.range)
		: parseDiffRoute(pull.versions, event.params.version, event.params.range);
	if (isRedirect(route)) {
		// a bad version falls back to the newest one, a bad range only drops itself
		const target = route.redirect === "latest" ? "latest" : event.params.version;
		redirect(307, `/${event.params.handle}/${event.params.repo}/pulls/${uri}/${target}`);
	}

	const currentVersion = pull.versions[route.version];

	// TODO: bobbin should hydrate the commit list with backlinked comment counts
	const commits = await listLog(ctx, sourceRepoDid as Did, currentVersion);
	const commentCounts = countCommentsByCommit(parent.comments);

	if (route.mode === "diff") {
		route.base =
			commits.find((commit) => commit.hash.startsWith(route.base))?.hash ??
			currentVersion.base;
		route.head =
			commits.find((commit) => commit.hash.startsWith(route.head))?.hash ??
			currentVersion.head;
	} else if (route.mode === "interdiff" && route.changeId) {
		route.changeId =
			commits.find((commit) => commit.changeId?.startsWith(route.changeId))?.changeId ?? "";
	}

	return {
		commits: commits.map((commit) => ({
			...commit,
			commentCount: commentCounts.get(commit.hash) ?? 0
		})),
		view: route,
		uri
	};
};
