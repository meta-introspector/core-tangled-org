<script lang="ts">
	import LanguageStats from "#lib/components/repo/LanguageStats.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<!-- the three totals, the share bar and the language table -->
		<Card padding="none" class="flex flex-col gap-lg p-md" aria-hidden="true">
			<div class="flex flex-wrap gap-x-xl gap-y-sm">
				{#each [0, 1, 2] as stat (stat)}
					<div class="flex flex-col gap-3xs">
						<div class="h-4 w-20 bone-pulse rounded-sm bg-background-muted"></div>
						<div class="h-7 w-16 bone-pulse rounded-sm bg-background-muted"></div>
					</div>
				{/each}
			</div>
			<div class="h-2 bone-pulse rounded-full bg-background-muted"></div>
			<div class="flex flex-col gap-sm">
				{#each [0, 1, 2, 3, 4] as row (row)}
					<div class="h-5 bone-pulse rounded-sm bg-background-muted"></div>
				{/each}
			</div>
		</Card>
	{/snippet}
	<LanguageStats languages={await data.languages} />
</Pending>
