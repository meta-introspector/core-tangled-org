<script lang="ts">
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import { repoKey, type RepoCardData } from "#lib/components/profile/types.ts";

	let { forks }: { forks: RepoCardData[] } = $props();
</script>

<div class="grid grid-cols-1 gap-md md:grid-cols-2 lg:grid-cols-3">
	{#each forks as repo (repoKey(repo))}
		<RepoCard {repo} padding="small" starButton={false} />
	{/each}
</div>
