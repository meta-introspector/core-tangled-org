<script lang="ts">
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<div
	class="flex w-fit min-w-0 items-center gap-1 overflow-x-auto rounded-sm border border-background-canvas bg-background-canvas px-3 py-1 whitespace-nowrap"
>
	{@render children()}
</div>
