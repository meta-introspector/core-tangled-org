<script lang="ts">
	import Users from "$icon/users";
	import Bones from "#lib/components/ui/Bones.svelte";
	import PagedListSkeleton from "#lib/components/profile/PagedListSkeleton.svelte";
	import RepoSearchForm from "#lib/components/profile/RepoSearchForm.svelte";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import profileFollowcardBordered from "#lib/bones/profile-followcard--bordered.bones.json";
	import profileNetworkvouchesManyVouches from "#lib/bones/profile-networkvouches--many-vouches.bones.json";
	import profileStringcardDefault from "#lib/bones/profile-stringcard--default.bones.json";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";

	interface Props {
		tab: string;
	}

	let { tab }: Props = $props();
</script>

{#if tab === "repos"}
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
{:else if tab === "starred"}
	<PagedListSkeleton
		title="Starred"
		switchable
		rowCapture={repoRepocardWithStarButton}
		rows={PROFILE_PAGE_LIMIT}
	/>
{:else if tab === "strings"}
	<PagedListSkeleton
		title="Strings"
		switchable
		rowCapture={profileStringcardDefault}
		rows={PROFILE_PAGE_LIMIT}
	/>
{:else if tab === "followers" || tab === "following"}
	<PagedListSkeleton
		title={tab === "followers" ? "Followers" : "Following"}
		icon={Users}
		rowCapture={profileFollowcardBordered}
		rows={PROFILE_PAGE_LIMIT}
	/>
{:else if tab === "vouches"}
	<Bones capture={profileNetworkvouchesManyVouches} />
{:else if tab === "settings"}
	<Bones capture={settingsSettingspanelContentSkeletonFixture} />
{/if}
