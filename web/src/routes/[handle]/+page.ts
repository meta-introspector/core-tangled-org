import type { Did } from "@atcute/lexicons/syntax";
import { cached } from "#lib/api/cache.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { settle, stream } from "#lib/api/load.ts";
import {
	fetchReposPage,
	fetchStringsPage,
	fetchStarredPage,
	fetchPeoplePage,
	fetchPinned,
	fetchProfileActivity,
	PROFILE_PAGE_LIMIT
} from "#lib/components/profile/pages.ts";
import { offsetFor, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

const TABS = [
	"overview",
	"repos",
	"starred",
	"strings",
	"followers",
	"following",
	"vouches",
	"settings"
] as const;
type Tab = (typeof TABS)[number];

const normalizeTab = (raw: string | null): Tab =>
	TABS.includes(raw as Tab) ? (raw as Tab) : "overview";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const tab = normalizeTab(event.url.searchParams.get("tab"));

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	// the tab fetches hang off identity without awaiting it, so the navigation commits right away
	const identity = Promise.resolve(parent.identity);
	const profile = Promise.resolve(parent.profile);
	const viewerDid = parent.auth?.did;
	const page = pageParam(event.url);
	const offset = offsetFor(page, PROFILE_PAGE_LIMIT);

	switch (tab) {
		case "repos": {
			const q = event.url.searchParams.get("q")?.trim();
			const repos = identity.then(({ did, handle }) =>
				cached(`profile:${viewerDid}:${did}:repos:${q ?? ""}:${page}`, 30_000, () =>
					fetchReposPage(ctx, {
						did: did as Did,
						handle,
						viewerDid,
						q: q || undefined,
						offset
					}).then((page) => page.items)
				)
			);
			return settle({ tab: "repos" as const, page, repos: stream(repos) });
		}
		case "strings": {
			const strings = identity.then(({ did, handle }) =>
				cached(`profile:${viewerDid}:${did}:strings:${page}`, 30_000, () =>
					fetchStringsPage(ctx, { did: did as Did, handle, offset }).then(
						(page) => page.items
					)
				)
			);
			return settle({ tab: "strings" as const, page, strings: stream(strings) });
		}
		case "followers":
		case "following": {
			const people = identity.then(({ did }) =>
				cached(`profile:${viewerDid}:${did}:${tab}:${page}`, 30_000, () =>
					fetchPeoplePage(ctx, {
						did: did as Did,
						viewerDid,
						direction: tab,
						offset
					}).then((page) => page.items)
				)
			);
			return settle({ tab, page, people: stream(people) });
		}
		case "vouches": {
			// network vouches require viewer auth, fetched client-side in VouchTab
			return settle({
				tab: "vouches" as const,
				isSelf: stream(identity.then(({ did }) => viewerDid === did))
			});
		}
		case "settings":
			return { tab: "settings" as const };
		case "starred": {
			const stars = identity.then(({ did }) =>
				cached(`profile:${viewerDid}:${did}:starred:${page}`, 30_000, () =>
					fetchStarredPage(ctx, { did: did as Did, viewerDid, offset }).then(
						(page) => page.items
					)
				)
			);
			return settle({ tab: "starred" as const, page, stars: stream(stars) });
		}
		case "overview":
		default: {
			const pinned = Promise.all([identity, profile]).then(([{ did, handle }, record]) =>
				fetchPinned(ctx, {
					keys: record?.pinnedRepositories ?? [],
					did: did as Did,
					handle,
					viewerDid
				})
			);
			const activity = identity.then(({ did, handle }) =>
				cached(`profile:${did}:activity`, 30_000, () =>
					fetchProfileActivity(ctx, { did, handle })
				)
			);
			// TODO: language logic
			return settle({
				tab: "overview" as const,
				overview: await settle({ pinned: stream(pinned), activity: stream(activity) })
			});
		}
	}
};
