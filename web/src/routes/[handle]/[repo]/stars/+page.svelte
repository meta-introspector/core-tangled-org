<script lang="ts">
	import StarredBy from "$lib/components/repo/StarredBy.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import starredByList from "$lib/bones/repo-starredbylist--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<TabPanel class="flex flex-col gap-4">
	<h2 class="typography-heading-4">Starred by</h2>

	<Pending>
		{#snippet skeleton()}
			<Bones capture={starredByList} />
		{/snippet}
		{@const starrers = await data.starrers}
		{#if starrers.length === 0}
			<p class="text-foreground-muted">No stars yet.</p>
		{:else}
			<div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
				{#each starrers as starrer (starrer.did)}
					<StarredBy
						did={starrer.did}
						handle={starrer.handle}
						createdAt={starrer.createdAt}
					/>
				{/each}
			</div>
		{/if}
	</Pending>
</TabPanel>
