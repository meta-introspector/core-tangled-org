<script lang="ts">
	import PinnedRepositories from "#lib/components/profile/PinnedRepositories.svelte";
	import ProfileActivity from "#lib/components/profile/ProfileActivity.svelte";
	import type { ProfileActivityData, RepoCardData } from "#lib/components/profile/types.ts";
	interface Props {
		pinned: RepoCardData[];
		activity: ProfileActivityData;
		handle: string;
		actor: string;
	}

	let { pinned, activity, handle, actor }: Props = $props();
</script>

<div class="space-y-xl">
	<ProfileActivity {activity} />
	<PinnedRepositories
		repositories={pinned}
		{actor}
		showOwner={pinned.some((repo) => repo.ownerHandle !== handle)}
	/>
</div>
