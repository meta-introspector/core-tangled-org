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

	const page = Promise.resolve(parent.versionPage).then((versionPage) => {
		if ("redirectTo" in versionPage) return versionPage;
		const { pull, commits } = versionPage;
		const route = event.params.version.includes("..")
			? parseInterdiffRoute(pull.versions, event.params.version, event.params.range)
			: parseDiffRoute(pull.versions, event.params.version, event.params.range);
		if (isRedirect(route)) {
			// the layout already vetted the version against the same parser, so the range is
			// the only thing left that can be bad -- drop it and keep the version
			const { handle, repo, aturi, version } = event.params;
			const redirectTo = `/${handle}/${repo}/pulls/${aturi}/${version}`;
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
				commits.find((commit) => commit.changeId?.startsWith(route.changeId))?.changeId ??
				"";
		}

		// the patch carries the same versions the page is about to diff, so it
		// downloads alongside the file list instead of after it - the component
		// picks up whichever files have already parsed by the time it mounts.
		// an interdiff's left side is a tree the mirror rebases in memory,
		// reachable by no ref, so only a plain version diff has a patch to stream
		if (
			browser &&
			route.mode === "diff" &&
			route.base &&
			route.head &&
			parent.publicConfig.knotMirrorUrl &&
			versionPage.sourceRepoDid
		) {
			getPatchStream(
				formatPatchUrl(parent.publicConfig.knotMirrorUrl, {
					repo: versionPage.sourceRepoDid as Did,
					from: route.base,
					to: route.head
				})
			);
		}

		return {
			...versionPage,
			view: route,
			uri: event.params.aturi
		};
	});

	if (!browser) await page;

	return settle({ page: stream(page) });
};
