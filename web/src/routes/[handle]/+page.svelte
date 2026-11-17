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
	import PagedListSkeleton from "#lib/components/profile/PagedListSkeleton.svelte";
	import RepoSearchForm from "#lib/components/profile/RepoSearchForm.svelte";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import profileFollowcardBordered from "#lib/bones/profile-followcard--bordered.bones.json";
	import profileNetworkvouchesManyVouches from "#lib/bones/profile-networkvouches--many-vouches.bones.json";
	import profileOverviewtabSkeletonFixture from "#lib/bones/profile-overviewtab--skeleton-fixture.bones.json";
	import profileStringcardDefault from "#lib/bones/profile-stringcard--default.bones.json";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";

	let { data } = $props();
</script>

{#snippet peopleSkeleton(title: string)}
	<PagedListSkeleton {title} rowCapture={profileFollowcardBordered} rows={PROFILE_PAGE_LIMIT} />
{/snippet}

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
			<PagedListSkeleton
				title="Repositories"
				switchable
				rowCapture={repoRepocardWithStarButton}
				rows={PROFILE_PAGE_LIMIT}
			>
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
			<PagedListSkeleton
				title="Starred"
				switchable
				rowCapture={repoRepocardWithStarButton}
				rows={PROFILE_PAGE_LIMIT}
			/>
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
			<PagedListSkeleton
				title="Strings"
				switchable
				rowCapture={profileStringcardDefault}
				rows={PROFILE_PAGE_LIMIT}
			/>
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
			{@render peopleSkeleton("Followers")}
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initialPage={data.page}
			initial={await data.people}
			total={counts.followers}
			did={identity.did}
			list="followers"
			title="Followers"
			emptyMessage="No followers yet."
		/>
	</Pending>
{:else if data.tab === "following"}
	<Pending>
		{#snippet skeleton()}
			{@render peopleSkeleton("Following")}
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initialPage={data.page}
			initial={await data.people}
			total={counts.following}
			did={identity.did}
			list="following"
			title="Following"
			emptyMessage="Not following anyone yet."
		/>
	</Pending>
{:else if data.tab === "members"}
	<Pending>
		{#snippet skeleton()}
			{@render peopleSkeleton("Members")}
		{/snippet}
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initialPage={data.page}
			initial={await data.people}
			total={counts.members}
			did={identity.did}
			list="members"
			title="Members"
			emptyMessage="No public members yet."
		/>
	</Pending>
{:else if data.tab === "vouches"}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={profileNetworkvouchesManyVouches} />
		{/snippet}
		{@const identity = await data.identity}
		<VouchTab did={identity.did} isSelf={await data.isSelf} profileHandle={identity.handle} />
	</Pending>
{:else if data.tab === "settings"}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={settingsSettingspanelContentSkeletonFixture} />
		{/snippet}
		<OrganizationSettingsTab
			identity={await data.identity}
			profile={await data.profile}
			delegationDid={data.publicConfig.delegationDid}
		/>
	</Pending>
{/if}
