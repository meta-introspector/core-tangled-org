<script lang="ts">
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
	import Bones from "#lib/components/ui/Bones.svelte";
	import ProfileTabSkeleton from "#lib/components/profile/ProfileTabSkeleton.svelte";
	import profileOverviewtabSkeletonFixture from "#lib/bones/profile-overviewtab--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

{#if data.tab === "overview"}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={profileOverviewtabSkeletonFixture} />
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
			<ProfileTabSkeleton tab="repos" />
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
			<ProfileTabSkeleton tab="starred" />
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
			<ProfileTabSkeleton tab="strings" />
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
			<ProfileTabSkeleton tab="followers" />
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
			<ProfileTabSkeleton tab="following" />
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
			<ProfileTabSkeleton tab="vouches" />
		{/snippet}
		{@const identity = await data.identity}
		<VouchTab did={identity.did} isSelf={await data.isSelf} profileHandle={identity.handle} />
	</Pending>
{:else if data.tab === "settings"}
	<Pending>
		{#snippet skeleton()}
			<ProfileTabSkeleton tab="settings" />
		{/snippet}
		<OrganizationSettingsTab
			identity={await data.identity}
			profile={await data.profile}
			delegationDid={data.publicConfig.delegationDid}
		/>
	</Pending>
{/if}
