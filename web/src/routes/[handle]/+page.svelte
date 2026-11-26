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
	import {
		PROFILE_PAGE_LIMIT,
		fetchMembersPage,
		fetchPeoplePage
	} from "#lib/components/profile/pages.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import type { BobbinContext } from "#lib/api/client.ts";
	import type { PersonData } from "#lib/components/profile/types.ts";
	import profileFollowcardBordered from "#lib/bones/profile-followcard--bordered.bones.json";
	import profileNetworkvouchesManyVouches from "#lib/bones/profile-networkvouches--many-vouches.bones.json";
	import profileOverviewtabSkeletonFixture from "#lib/bones/profile-overviewtab--skeleton-fixture.bones.json";
	import profileStringcardDefault from "#lib/bones/profile-stringcard--default.bones.json";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";

	let { data } = $props();
	const auth = getAuth();

	const fetchPeople =
		(direction: "followers" | "following") =>
		async (ctx: BobbinContext, offset: number): Promise<PersonData[]> =>
			fetchPeoplePage(ctx, {
				did: (await data.identity).did,
				viewerDid: auth.currentDid ?? undefined,
				direction,
				offset
			}).then((p) => p.items);

	const fetchOrgMembers = async (ctx: BobbinContext, offset: number): Promise<PersonData[]> =>
		fetchMembersPage(ctx, {
			did: (await data.identity).did,
			viewerDid: auth.currentDid ?? undefined,
			offset
		}).then((p) => p.items);
</script>

{#snippet peopleSkeleton(title: string)}
	<PagedListSkeleton {title} rowCapture={profileFollowcardBordered} rows={PROFILE_PAGE_LIMIT} />
{/snippet}

{#snippet peopleTab(
	title: string,
	emptyMessage: string,
	total: number | undefined,
	fetchPage: (ctx: BobbinContext, offset: number) => Promise<PersonData[]>,
	page: number,
	initial: PersonData[]
)}
	<Pending>
		{#snippet skeleton()}
			{@render peopleSkeleton(title)}
		{/snippet}
		<PeopleTab initialPage={page} {initial} {title} {emptyMessage} {total} {fetchPage} />
	</Pending>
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
				members={await data.overview.members}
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
	{@render peopleTab(
		"Followers",
		"No followers yet.",
		(await data.counts).followers,
		fetchPeople("followers"),
		data.page,
		await data.people
	)}
{:else if data.tab === "following"}
	{@render peopleTab(
		"Following",
		"Not following anyone yet.",
		(await data.counts).following,
		fetchPeople("following"),
		data.page,
		await data.people
	)}
{:else if data.tab === "members"}
	{@render peopleTab(
		"Members",
		"No public members yet.",
		undefined,
		fetchOrgMembers,
		data.page,
		await data.people
	)}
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
		<OrganizationSettingsTab identity={await data.identity} profile={await data.profile} />
	</Pending>
{/if}
