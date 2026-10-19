import { browser } from "$app/environment";
import { redirect } from "@sveltejs/kit";
import { formatPatchUrl } from "$lib/api/knotmirror";
import { getPatchStream } from "$lib/api/patchStream";
import { isRedirect, parseDiffRoute, parseInterdiffRoute } from "$lib/api/pullRoute";
import { settle, stream } from "$lib/api/load";
import type { Did } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

// nothing here touches the network: the commit list comes from the version layout, and
// resolving the range against it is arithmetic, so narrowing a range is a free navigation
export const load: PageLoad = async (event) => {
	const parent = await event.parent();

	const page = Promise.all([parent.repo, parent.pullPage, parent.versionPage]).then(
		([repo, pullPage, versionPage]) => {
			if ("redirectTo" in versionPage) return versionPage;
			const { pull } = pullPage;
			const { commits } = versionPage;
			const route = pullPage.versionsFailed
				? parseDiffRoute([], "latest")
				: event.params.version.includes("..")
					? parseInterdiffRoute(pull.versions, event.params.version, event.params.range)
					: parseDiffRoute(pull.versions, event.params.version, event.params.range);
			if (isRedirect(route)) {
				// the layout already vetted the version against the same parser, so the range is
				// the only thing left that can be bad -- drop it and keep the version
				const { handle, repo, rkey, version } = event.params;
				const redirectTo = `/${handle}/${repo}/pulls/${rkey}/${version}`;
				if (!browser) redirect(307, redirectTo);
				return { redirectTo };
			}

			const currentVersion = pull.versions[route.version];

			if (route.mode === "diff") {
				route.base =
					commits.find((commit) => commit.hash.startsWith(route.base))?.hash ??
					currentVersion?.base ??
					"";
				route.head =
					commits.find((commit) => commit.hash.startsWith(route.head))?.hash ??
					currentVersion?.head ??
					"";
			} else if (route.mode === "interdiff" && route.changeId) {
				route.changeId =
					commits.find((commit) => commit.changeId?.startsWith(route.changeId))
						?.changeId ?? "";
			}

			// the patch carries the same versions the page is about to diff, so it
			// downloads alongside the file list instead of after it - the component
			// picks up whichever files have already parsed by the time it mounts.
			// an interdiff's left side is a tree the mirror rebases in memory,
			// reachable by no ref, so only a plain version diff has a patch to stream
			if (
				browser &&
				!versionPage.commitsFailed &&
				route.mode === "diff" &&
				route.base &&
				route.head &&
				pullPage.sourceRepoDid
			) {
				getPatchStream(
					formatPatchUrl(parent.publicConfig.bobbinUrl, {
						repo: pullPage.sourceRepoDid as Did,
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
