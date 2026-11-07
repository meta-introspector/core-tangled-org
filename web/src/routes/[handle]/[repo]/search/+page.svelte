<script lang="ts">
	import CodeSearchView from "#lib/components/search/CodeSearchView.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<!-- the search bar over a few file matches -->
		<Card class="flex flex-col gap-sm" aria-hidden="true">
			<div class="h-8 bone-pulse rounded-md bg-background-muted"></div>
			{#each [0, 1, 2] as row (row)}
				<div class="h-24 bone-pulse rounded-md bg-background-muted"></div>
			{/each}
		</Card>
	{/snippet}
	{@const repo = await data.repo}
	<CodeSearchView
		query={data.query}
		repo={{
			ownerHandle: repo.ownerHandle,
			repoName: repo.name,
			repoDid: repo.repoDid
		}}
	/>
</Pending>
