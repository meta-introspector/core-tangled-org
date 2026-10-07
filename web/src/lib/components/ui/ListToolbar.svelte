<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const listToolbar = tv({
		slots: {
			root: "grid grid-cols-[auto_minmax(0,1fr)_auto] items-stretch gap-xs",
			search: "col-span-3 flex min-w-0 sm:col-span-1 sm:col-start-2",
			filters: "flex sm:row-start-1",
			trailing: "col-start-3 row-start-2 flex items-center justify-self-end sm:row-start-1"
		}
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		search?: Snippet;
		filters?: Snippet;
		trailing?: Snippet;
	}

	let { search, filters, trailing }: Props = $props();

	const classes = listToolbar();
</script>

<div class={classes.root()}>
	{#if search}
		<div class={classes.search()}>
			{@render search()}
		</div>
	{/if}

	{#if filters}
		<div class={classes.filters()}>
			{@render filters()}
		</div>
	{/if}

	{#if trailing}
		<div class={classes.trailing()}>
			{@render trailing()}
		</div>
	{/if}
</div>
