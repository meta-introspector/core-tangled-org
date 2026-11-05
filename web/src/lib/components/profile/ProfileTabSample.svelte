<script lang="ts">
	import { getAuth } from "#lib/auth.svelte.ts";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import NetworkVouches from "#lib/components/profile/NetworkVouches.svelte";
	import { manyVouches } from "#lib/components/profile/NetworkVouches.samples.ts";
	import {
		personRows,
		repoRows,
		starRows,
		stringRows
	} from "#lib/components/profile/PagedList.samples.ts";
	import { counts, identity } from "#lib/components/profile/ProfileChrome.samples.ts";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import { activity, pinned } from "#lib/components/profile/tabs/OverviewTab.samples.ts";
	import PeopleTab from "#lib/components/profile/tabs/PeopleTab.svelte";
	import RepoListTab from "#lib/components/profile/tabs/RepoListTab.svelte";
	import StarredTab from "#lib/components/profile/tabs/StarredTab.svelte";
	import StringListTab from "#lib/components/profile/tabs/StringListTab.svelte";

	let { tab, organization = false }: { tab: string; organization?: boolean } = $props();

	const auth = getAuth();
</script>

{#if tab === "repos"}
	<RepoListTab
		initialPage={1}
		initial={repoRows(PROFILE_PAGE_LIMIT)}
		total={counts.repos}
		did={identity.did}
		handle={identity.handle}
	/>
{:else if tab === "starred"}
	<StarredTab
		initialPage={1}
		initial={{ items: starRows(PROFILE_PAGE_LIMIT), dropped: 0 }}
		total={counts.stars}
		did={identity.did}
	/>
{:else if tab === "strings"}
	<StringListTab
		initialPage={1}
		initial={stringRows(PROFILE_PAGE_LIMIT)}
		total={counts.strings}
		did={identity.did}
		handle={identity.handle}
	/>
{:else if tab === "followers" || tab === "following"}
	<PeopleTab
		initialPage={1}
		initial={personRows(PROFILE_PAGE_LIMIT)}
		total={counts[tab]}
		did={identity.did}
		direction={tab}
		title={tab === "followers" ? "Followers" : "Following"}
		emptyMessage=""
	/>
{:else if tab === "vouches" && !auth.agent}
	<EmptyState message="Sign in to view the vouch network." />
{:else if tab === "vouches"}
	<NetworkVouches subject={identity.handle} vouches={manyVouches} popover={false} />
{:else if tab === "overview" && organization}
	<OrganizationOverviewTab {pinned} actor={identity.handle} />
{:else if tab === "overview"}
	<OverviewTab {pinned} {activity} handle={identity.handle} actor={identity.handle} />
{/if}
