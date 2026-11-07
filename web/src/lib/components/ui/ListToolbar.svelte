<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const listToolbar = tv({
		slots: {
			root: "flex flex-wrap items-stretch gap-xs sm:grid sm:grid-cols-[auto_minmax(0,1fr)_auto]",
			search: "flex min-w-0 basis-full sm:col-start-2",
			filters: "flex max-w-full sm:row-start-1",
			trailing:
				"ms-auto flex items-center sm:col-start-3 sm:row-start-1 sm:ms-0 sm:justify-self-end"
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
