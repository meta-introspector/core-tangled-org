import { cached } from "#lib/api/cache.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { settle, stream } from "#lib/api/load.ts";
import {
	fetchReposPage,
	fetchStringsPage,
	fetchStarredPage,
	fetchPeoplePage,
	fetchMembersPage,
	fetchPinned,
	fetchProfileActivity,
	PROFILE_PAGE_LIMIT
} from "#lib/components/profile/pages.ts";
import type { PersonData } from "#lib/components/profile/types.ts";
import { offsetFor, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";
import { normalizeTab } from "./tabs.ts";

const OVERVIEW_MEMBER_LIMIT = 5;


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
	const overviewTab = async () => {
		const pinned = Promise.all([identity, profile]).then(([{ did, handle }, record]) =>
			fetchPinned(ctx, {
				keys: record?.pinnedRepositories ?? [],
				did,
				handle,
				viewerDid
			})
		);
		const activity = identity.then(({ did, handle }) =>
			cached(`profile:${did}:activity`, 30_000, () =>
				fetchProfileActivity(ctx, { did, handle })
			)
		);
		const members = Promise.all([identity, profile]).then(([{ did }, record]) =>
			record?.isOrganization
				? cached(`profile:${viewerDid}:${did}:members`, 30_000, () =>
						fetchMembersPage(ctx, { did, viewerDid, limit: OVERVIEW_MEMBER_LIMIT })
					).then((p) => p.items)
				: []
		);
		// TODO: language logic
		return settle({
			tab: "overview" as const,
			overview: await settle({
				pinned: stream(pinned),
				activity: stream(activity),
				members: stream(members)
			})
		});
	};

	const people = (
		tab: "followers" | "following" | "members",
		fetcher: (did: string, offset: number | undefined) => Promise<PersonData[]>
	) => {
		const items = identity.then(({ did }) =>
			cached(`profile:${viewerDid}:${did}:${tab}:${page}`, 30_000, () => fetcher(did, offset))
		);
		return settle({ tab, page, people: stream(items) });
	};

	switch (tab) {
		case "repos": {
			const q = event.url.searchParams.get("q")?.trim();
			const repos = identity.then(({ did, handle }) =>
				cached(`profile:${viewerDid}:${did}:repos:${q ?? ""}:${page}`, 30_000, () =>
					fetchReposPage(ctx, {
						did,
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
					fetchStringsPage(ctx, { did, handle, offset }).then((page) => page.items)
				)
			);
			return settle({ tab: "strings" as const, page, strings: stream(strings) });
		}
		case "followers":
		case "following":
			return people(tab, (did, offset) =>
				fetchPeoplePage(ctx, { did, viewerDid, direction: tab, offset }).then(
					(p) => p.items
				)
			);
		case "vouches": {
			// network vouches require viewer auth, fetched client-side in VouchTab
			return settle({
				tab: "vouches" as const,
				isSelf: stream(identity.then(({ did }) => viewerDid === did))
			});
		}
		case "members": {
			if (!(await profile)?.isOrganization) return overviewTab();
			return people("members", (did, offset) =>
				fetchMembersPage(ctx, { did, viewerDid, offset }).then((p) => p.items)
			);
		}
		case "settings":
			return { tab: "settings" as const };
		case "starred": {
			const stars = Promise.all([identity, parent.counts]).then(([{ did }, counts]) =>
				fetchStarredPage(ctx, { did, viewerDid, page, total: counts.stars })
			);
			return settle({ tab: "starred" as const, page, stars: stream(stars) });
		}
		default:
			return overviewTab();
	}
};
