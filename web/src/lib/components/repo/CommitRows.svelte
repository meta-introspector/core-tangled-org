<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		columns?: string;
		class?: string;
		children: Snippet;
	}

	let { columns, class: className, children }: Props = $props();

	const gridColumns = $derived(
		columns ?? "md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_max-content]"
	);
</script>

<!--
	the list owns the columns and every row subscribes to them with subgrid, so the
	trailing column measures the widest pipeline-and-timestamp cell in the whole
	list instead of the one cell in its own row. a page where nothing ran ci
	collapses that column down to the timestamp alone.
-->
<div
	class="{className} flex flex-col gap-sm px-2.5 py-md md:grid md:gap-x-xl md:gap-y-0 md:p-0 {gridColumns}"
>
	{@render children()}
</div>
