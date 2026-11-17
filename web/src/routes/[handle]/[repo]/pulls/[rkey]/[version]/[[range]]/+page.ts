import { browser } from "$app/env";
import { redirect } from "@sveltejs/kit";
import { formatPatchUrl } from "#lib/api/knotmirror.ts";
import { getPatchStream } from "#lib/api/patchStream.ts";
import { preferredDiffFold } from "#lib/components/repo/diffFold.svelte.ts";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "#lib/api/pullRoute.ts";
import { settle, stream } from "#lib/api/load.ts";
import type { Did } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

// nothing here touches the network: the commit list comes from the version layout, and
// resolving the range against it is arithmetic, so narrowing a range is a free navigation
export const load: PageLoad = async (event) => {
	const parent = await event.parent();

	const page = Promise.all([parent.repo, parent.pullPage, parent.versionPage]).then(
		([repo, pullPage, versionPage]) => {
			if (versionPage.redirectTo !== undefined) return { redirectTo: versionPage.redirectTo };
			const { pull } = pullPage;
			const { commits } = versionPage;
			const route = pullPage.versionsFailed
				? parseDiffRoute([], "latest")
				: event.params.version.includes("..")
					? parseInterdiffRoute(pull.versions, event.params.version, event.params.range)
					: parseDiffRoute(pull.versions, event.params.version, event.params.range);
			const { handle, repo: repoName, rkey, version } = event.params;
			const dropRange = () => {
				const redirectTo = `/${handle}/${repoName}/pulls/${rkey}/${version}`;
				if (!browser) redirect(307, redirectTo);
				return { redirectTo };
			};
			// the layout checked the version already, so a bad range is the only thing to drop
			if (isRedirect(route)) return dropRange();
			const currentVersion = pull.versions[route.version];
			const resolveSha = (sha: string, end?: string) =>
				commits.find((commit) => commit.hash.startsWith(sha))?.hash ??
				(end?.startsWith(sha) ? end : undefined);

			if (route.mode === "diff") {
				const base = resolveSha(route.base, currentVersion?.base);
				const head = resolveSha(route.head, currentVersion?.head);
				// a range can parse fine and still name commits this version lacks
				if (event.params.range && !(base && head)) return dropRange();
				route.base = base ?? currentVersion?.base ?? "";
				route.head = head ?? currentVersion?.head ?? "";
			} else if (route.mode === "interdiff" && route.changeId) {
				route.changeId =
					commits.find((commit) => commit.changeId?.startsWith(route.changeId))
						?.changeId ?? "";
			}

			// the patch carries the same versions the page is about to diff, so it
			// downloads alongside the file list instead of after it - the component
			// picks up whichever files have already parsed by the time it mounts.
			// an interdiff's left side is a tree the mirror rebases in memory,
			// reachable by no ref, so only a plain version diff has a patch to stream,
			// and only for one commit (see PatchStream)
			const rowOf = (hash: string, missing: number) => {
				const row = commits.findIndex((commit) => commit.hash === hash);
				return row === -1 ? missing : row;
			};
			const oneCommit =
				route.mode === "diff" &&
				rowOf(route.base, commits.length) - rowOf(route.head, 0) === 1;
			if (
				browser &&
				preferredDiffFold(parent.diffFold) === "expanded" &&
				!versionPage.commitsFailed &&
				route.mode === "diff" &&
				oneCommit &&
				route.base &&
				route.head &&
				repo.repoDid
			) {
				getPatchStream(
					formatPatchUrl(parent.publicConfig.bobbinUrl, {
						repo: repo.repoDid as Did,
						from: route.base,
						to: route.head
					})
				);
			}

			return {
				...pullPage,
				...versionPage,
				repo,
				view: route,
				uri: pull.uri
			};
		}
	);

	if (!browser) await page;

	return settle({ page: stream(page) });
};
