<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		ci?: boolean;
		class?: string;
		children: Snippet;
	}

	let { ci = false, class: className, children }: Props = $props();

	const gridColumns = $derived(
		ci
			? "md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_max-content_max-content]"
			: "md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_max-content]"
	);
</script>

<div
	class="{className} flex flex-col gap-sm px-2.5 py-md md:grid md:gap-x-xl md:gap-y-0 md:p-0 {gridColumns}"
>
	{@render children()}
</div>
