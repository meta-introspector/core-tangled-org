import type { Did } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "$lib/api/client";
import { toHttpError } from "$lib/api/load";
import {
	fetchReposPage,
	fetchStringsPage,
	fetchStarredPage,
	fetchPeoplePage,
	fetchPinned
} from "$lib/components/profile/pages";
import type { PageLoad } from "./$types";

const TABS = [
	"overview",
	"repos",
	"starred",
	"strings",
	"followers",
	"following",
	"vouches"
] as const;
type Tab = (typeof TABS)[number];

const normalizeTab = (raw: string | null): Tab => TABS.find((tab) => tab === raw) ?? "overview";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const tab = normalizeTab(event.url.searchParams.get("tab"));

	if (parent.notJoined) return { tab: "overview" as const, overview: { pinned: [] } };

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	// SAFETY: the layout resolved this identity before the page loaded, so did is a real did.
	const did = parent.identity.did as Did;
	const handle = parent.identity.handle;
	const viewerDid = parent.auth?.did;

	try {
		switch (tab) {
			case "repos": {
				const q = event.url.searchParams.get("q")?.trim();
				const page = await fetchReposPage(ctx, {
					did,
					handle,
					viewerDid,
					q: q || undefined
				});
				return { tab: "repos" as const, repos: page.items };
			}
			case "strings": {
				const page = await fetchStringsPage(ctx, { did, handle });
				return { tab: "strings" as const, strings: page.items };
			}
			case "followers":
			case "following": {
				const page = await fetchPeoplePage(ctx, { did, viewerDid, direction: tab });
				return { tab, people: page.items } as const;
			}
			case "vouches": {
				// the vouch network is specific to the viewer and needs a request with
				// service auth, so VouchTab reads it in the browser. this load has
				// nothing to prefetch for it.
				return {
					tab: "vouches" as const,
					isSelf: viewerDid === did,
					profileHandle: handle
				};
			}
			case "starred": {
				const page = await fetchStarredPage(ctx, { did, viewerDid });
				return { tab: "starred" as const, stars: page.items };
			}
			case "overview":
			default: {
				const pinned = await fetchPinned(ctx, {
					keys: parent.profile?.pinnedRepositories ?? [],
					handle,
					viewerDid
				});
				return { tab: "overview" as const, overview: { pinned } };
			}
		}
	} catch (cause) {
		console.error("Page load error:", cause);
		toHttpError(cause, "Could not load profile data");
	}
};
