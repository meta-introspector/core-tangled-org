<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		columns?: string;
		/** the repo has a spindle, so rows will grow a pipeline badge once statuses land */
		hasCi?: boolean;
		class?: string;
		children: Snippet;
	}

	let { columns, hasCi = false, class: className, children }: Props = $props();

	// reserving the trailing column keeps the list from reflowing when the ci
	// badges stream in; a repo without ci still collapses it to the timestamp
	const gridColumns = $derived(
		columns ??
			(hasCi
				? "md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_minmax(7rem,max-content)]"
				: "md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_max-content]")
	);
</script>

<!--
	the list owns the columns and every row subscribes to them with subgrid, so the
	trailing column measures the widest pipeline-and-timestamp cell in the whole
	list instead of the one cell in its own row. a page where nothing ran ci
	collapses that column down to the timestamp alone.
-->
<div class="{className} md:grid md:gap-x-xl {gridColumns}">
	{@render children()}
</div>
