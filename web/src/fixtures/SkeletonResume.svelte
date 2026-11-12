<script lang="ts">
	import { Skeleton } from "skullet/svelte";

	let rows = $state<string[] | null>(["first"]);
	export const show = (next: string[] | null) => {
		rows = next;
	};
</script>

<Skeleton data={rows} sample={["sample"]} label="Loading">
	{#snippet children(items)}
		{#each items as item (item)}<p>{item}</p>{/each}
	{/snippet}
</Skeleton>
