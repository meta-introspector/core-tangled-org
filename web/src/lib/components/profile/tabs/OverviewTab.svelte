<script lang="ts">
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import Section from "$lib/components/ui/Section.svelte";
	import ProfileActivity from "$lib/components/profile/ProfileActivity.svelte";
	import {
		repoKey,
		type ProfileActivityData,
		type RepoCardData
	} from "$lib/components/profile/types";
	interface Props {
		pinned: RepoCardData[];
		activity: ProfileActivityData;
		handle: string;
	}

	let { pinned, activity, handle }: Props = $props();
</script>

<div class="grid grid-cols-1 gap-6 md:grid-cols-8">
	<div class="order-1 md:col-span-4">
		<Section
			title="Pinned repositories"
			empty={pinned.length === 0}
			emptyMessage="No pinned repositories."
		>
			{#each pinned as repo (repoKey(repo))}
				<RepoCard {repo} starButton={false} showOwner={repo.ownerHandle !== handle} />
			{/each}
		</Section>
	</div>

	<section class="order-2 md:col-span-4">
		<h2 class="px-2 pb-4 typography-paragraph-large font-medium">Activity</h2>
		<ProfileActivity {activity} />
	</section>
</div>
