<script lang="ts">
	import SettingsSkeleton from "#lib/components/settings/SettingsSkeleton.svelte";
	import Users from "$icon/users";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import PeopleTab from "#lib/components/profile/tabs/PeopleTab.svelte";
	import RepoListTab from "#lib/components/profile/tabs/RepoListTab.svelte";
	import StarredTab from "#lib/components/profile/tabs/StarredTab.svelte";
	import StringListTab from "#lib/components/profile/tabs/StringListTab.svelte";
	import VouchTab from "#lib/components/profile/tabs/VouchTab.svelte";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import OrganizationSettingsTab from "#routes/[handle]/settings/OrganizationSettingsTab.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { Skeleton } from "skullet/svelte";
	import PagedListSkeleton from "#lib/components/profile/PagedListSkeleton.svelte";
	import RepoSearchForm from "#lib/components/profile/RepoSearchForm.svelte";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import { pageRows } from "#lib/components/profile/pagination.svelte.ts";
	import type { ProfileCounts } from "#lib/components/profile/types.ts";
	import { getProfileCounts } from "#lib/components/profile/counts.svelte.ts";
	import NetworkVouchesSkeleton from "#lib/components/profile/NetworkVouchesSkeleton.svelte";
	import FollowCard from "#lib/components/profile/FollowCard.svelte";
	import StringCard from "#lib/components/profile/StringCard.svelte";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { pinned, activity } from "#lib/components/profile/tabs/OverviewTab.samples.ts";
	import { person } from "#lib/components/profile/FollowCard.samples.ts";
	import { entry } from "#lib/components/profile/StringCard.samples.ts";
	import { repo } from "#lib/components/repo/RepoCard.samples.ts";

	let { data } = $props();

	const profileCounts = getProfileCounts();
	const rows = (name: keyof ProfileCounts) =>
		pageRows(data.page ?? 1, PROFILE_PAGE_LIMIT, profileCounts?.value[name]);
</script>

{#snippet personRow()}
	<FollowCard person={{ ...person, isSelf: false }} border={true} />
{/snippet}

{#snippet repoRow()}
	<RepoCard {repo} uniformHeight layout={listView.current === "cards" ? "card" : "row"} />
{/snippet}

{#snippet stringRow()}
	<StringCard {entry} layout={listView.current === "cards" ? "card" : "row"} />
{/snippet}

{#snippet peopleSkeleton(title: string, count: number)}
	<PagedListSkeleton {title} icon={Users} row={personRow} rows={count} />
{/snippet}

{#if data.tab === "overview"}
	<Pending>
		{#snippet skeleton()}
			<Skeleton loading>
				<OverviewTab {pinned} {activity} handle="wren.tngl.sh" actor="wren.tngl.sh" />
			</Skeleton>
		{/snippet}
		{@const identity = await data.identity}
		{@const profile = await data.profile}
		{#if profile?.isOrganization}
			<OrganizationOverviewTab
				pinned={await data.overview.pinned}
				actor={profileIdentifier(identity.handle, identity.did)}
				repos={(await data.counts).repos}
			/>
		{:else}
			<OverviewTab
				pinned={await data.overview.pinned}
				activity={await data.overview.activity}
				handle={identity.handle}
				actor={profileIdentifier(identity.handle, identity.did)}
			/>
		{/if}
	</Pending>
{:else if data.tab === "repos"}
	<Pending key={data.repos}>
		{#snippet skeleton()}
			<PagedListSkeleton title="Repositories" switchable row={repoRow} rows={rows("repos")}>
				{#snippet header()}
					<RepoSearchForm />
				{/snippet}
			</PagedListSkeleton>
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<RepoListTab
			initialPage={data.page}
			initial={await data.repos}
			total={counts.repos}
			did={identity.did}
			handle={identity.handle}
		/>
	</Pending>
{:else if data.tab === "starred"}
	<Pending>
		{#snippet skeleton()}
			<PagedListSkeleton title="Starred" switchable row={repoRow} rows={rows("stars")} />
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<StarredTab
			initialPage={data.page}
			initial={await data.stars}
			total={counts.stars}
			did={identity.did}
		/>
	</Pending>
{:else if data.tab === "strings"}
	<Pending>
		{#snippet skeleton()}
			<PagedListSkeleton title="Strings" switchable row={stringRow} rows={rows("strings")} />
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<StringListTab
			initialPage={data.page}
			initial={await data.strings}
			total={counts.strings}
			did={identity.did}
			handle={identity.handle}
		/>
	</Pending>
{:else if data.tab === "followers"}
	<Pending>
		{#snippet skeleton()}
			{@render peopleSkeleton("Followers", rows("followers"))}
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initialPage={data.page}
			initial={await data.people}
			total={counts.followers}
			did={identity.did}
			direction="followers"
			title="Followers"
			emptyMessage="No followers yet."
		/>
	</Pending>
{:else if data.tab === "following"}
	<Pending>
		{#snippet skeleton()}
			{@render peopleSkeleton("Following", rows("following"))}
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initialPage={data.page}
			initial={await data.people}
			total={counts.following}
			did={identity.did}
			direction="following"
			title="Following"
			emptyMessage="Not following anyone yet."
		/>
	</Pending>
{:else if data.tab === "vouches"}
	<Pending>
		{#snippet skeleton()}
			<NetworkVouchesSkeleton />
		{/snippet}
		{@const identity = await data.identity}
		<VouchTab did={identity.did} isSelf={await data.isSelf} profileHandle={identity.handle} />
	</Pending>
{:else if data.tab === "settings"}
	<Pending>
		{#snippet skeleton()}
			<SettingsSkeleton />
		{/snippet}
		<OrganizationSettingsTab
			identity={await data.identity}
			profile={await data.profile}
			delegationDid={data.publicConfig.delegationDid}
		/>
	</Pending>
{/if}
