<script lang="ts">
	import SettingsSkeleton from "#lib/components/settings/SettingsSkeleton.svelte";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { joined, peek } from "#lib/joined.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import PeopleTab from "#lib/components/profile/tabs/PeopleTab.svelte";
	import RepoListTab from "#lib/components/profile/tabs/RepoListTab.svelte";
	import StarredTab from "#lib/components/profile/tabs/StarredTab.svelte";
	import StringListTab from "#lib/components/profile/tabs/StringListTab.svelte";
	import VouchTab from "#lib/components/profile/tabs/VouchTab.svelte";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import OrganizationSettingsTab from "#routes/[handle]/settings/OrganizationSettingsTab.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import { pageRows } from "#lib/components/profile/pagination.svelte.ts";
	import type { ProfileCounts } from "#lib/components/profile/types.ts";
	import { getProfileCounts } from "#lib/components/profile/counts.svelte.ts";
	import NetworkVouchesSkeleton from "#lib/components/profile/NetworkVouchesSkeleton.svelte";
	import {
		pinned as samplePinned,
		activity as sampleActivity
	} from "#lib/components/profile/tabs/OverviewTab.samples.ts";
	import {
		identity as sampleIdentity,
		profile as sampleProfile,
		counts as sampleCounts
	} from "#lib/components/profile/ProfileChrome.samples.ts";
	import {
		personRows,
		repoRows,
		starRows,
		stringRows
	} from "#lib/components/profile/PagedList.samples.ts";

	let { data } = $props();

	const profileCounts = getProfileCounts();
	const rows = (name: keyof ProfileCounts) =>
		pageRows(data.page ?? 1, PROFILE_PAGE_LIMIT, profileCounts?.value[name]);

	const overview = $derived(
		data.tab === "overview"
			? joined(
					data.identity,
					data.profile,
					data.counts,
					data.overview.pinned,
					data.overview.activity
				)
			: null
	);
	const repos = $derived(
		data.tab === "repos" ? joined(data.identity, data.counts, data.repos) : null
	);
	const stars = $derived(
		data.tab === "starred" ? joined(data.identity, data.counts, data.stars) : null
	);
	const strings = $derived(
		data.tab === "strings" ? joined(data.identity, data.counts, data.strings) : null
	);
	const people = $derived(
		data.tab === "followers" || data.tab === "following"
			? joined(data.identity, data.counts, data.people)
			: null
	);
	const vouches = $derived(data.tab === "vouches" ? joined(data.identity, data.isSelf) : null);
	const settings = $derived(data.tab === "settings" ? joined(data.identity, data.profile) : null);
</script>

{#if data.tab === "overview"}
	<Skeleton
		data={overview}
		sample={[
			sampleIdentity,
			peek(data.profile) ?? sampleProfile,
			sampleCounts,
			samplePinned,
			sampleActivity
		]}
		label="Loading overview"
		errorMessage={rethrow}
	>
		{#snippet children([identity, profile, counts, pinned, activity])}
			{#if profile?.isOrganization}
				<OrganizationOverviewTab
					{pinned}
					actor={profileIdentifier(identity.handle, identity.did)}
					repos={counts.repos}
				/>
			{:else}
				<OverviewTab
					{pinned}
					{activity}
					handle={identity.handle}
					actor={profileIdentifier(identity.handle, identity.did)}
				/>
			{/if}
		{/snippet}
	</Skeleton>
{:else if data.tab === "repos"}
	<Skeleton
		data={repos}
		sample={[sampleIdentity, sampleCounts, repoRows(rows("repos"))]}
		label="Loading repositories"
		errorMessage={rethrow}
	>
		{#snippet children([identity, counts, repos])}
			{#key repos}
				<RepoListTab
					initialPage={data.page}
					initial={repos}
					total={counts.repos}
					did={identity.did}
					handle={identity.handle}
				/>
			{/key}
		{/snippet}
	</Skeleton>
{:else if data.tab === "starred"}
	<Skeleton
		data={stars}
		sample={[sampleIdentity, sampleCounts, { items: starRows(rows("stars")), dropped: 0 }]}
		label="Loading starred"
		errorMessage={rethrow}
	>
		{#snippet children([identity, counts, stars])}
			<StarredTab
				initialPage={data.page}
				initial={stars}
				total={counts.stars}
				did={identity.did}
			/>
		{/snippet}
	</Skeleton>
{:else if data.tab === "strings"}
	<Skeleton
		data={strings}
		sample={[sampleIdentity, sampleCounts, stringRows(rows("strings"))]}
		label="Loading strings"
		errorMessage={rethrow}
	>
		{#snippet children([identity, counts, strings])}
			<StringListTab
				initialPage={data.page}
				initial={strings}
				total={counts.strings}
				did={identity.did}
				handle={identity.handle}
			/>
		{/snippet}
	</Skeleton>
{:else if data.tab === "followers"}
	<Skeleton
		data={people}
		sample={[sampleIdentity, sampleCounts, personRows(rows("followers"))]}
		label="Loading followers"
		errorMessage={rethrow}
	>
		{#snippet children([identity, counts, people])}
			<PeopleTab
				initialPage={data.page}
				initial={people}
				total={counts.followers}
				did={identity.did}
				direction="followers"
				title="Followers"
				emptyMessage="No followers yet."
			/>
		{/snippet}
	</Skeleton>
{:else if data.tab === "following"}
	<Skeleton
		data={people}
		sample={[sampleIdentity, sampleCounts, personRows(rows("following"))]}
		label="Loading following"
		errorMessage={rethrow}
	>
		{#snippet children([identity, counts, people])}
			<PeopleTab
				initialPage={data.page}
				initial={people}
				total={counts.following}
				did={identity.did}
				direction="following"
				title="Following"
				emptyMessage="Not following anyone yet."
			/>
		{/snippet}
	</Skeleton>
{:else if data.tab === "vouches"}
	<Skeleton data={vouches} errorMessage={rethrow}>
		{#snippet skeleton()}
			<NetworkVouchesSkeleton />
		{/snippet}
		{#snippet children([identity, isSelf])}
			<VouchTab did={identity.did} {isSelf} profileHandle={identity.handle} />
		{/snippet}
	</Skeleton>
{:else if data.tab === "settings"}
	<Skeleton data={settings} errorMessage={rethrow}>
		{#snippet skeleton()}
			<SettingsSkeleton />
		{/snippet}
		{#snippet children([identity, profile])}
			<OrganizationSettingsTab
				{identity}
				{profile}
				delegationDid={data.publicConfig.delegationDid}
			/>
		{/snippet}
	</Skeleton>
{/if}
