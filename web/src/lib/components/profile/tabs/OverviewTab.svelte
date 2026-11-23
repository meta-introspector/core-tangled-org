<script lang="ts">
	import PinnedRepositories from "#lib/components/profile/PinnedRepositories.svelte";
	import ProfileActivityChart from "#lib/components/profile/ProfileActivityChart.svelte";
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
	<PinnedRepositories
		repositories={pinned}
		{actor}
		showOwner={pinned.some((repo) => repo.ownerHandle !== handle)}
	/>
	<ProfileActivityChart {activity} />
</div>
