<script lang="ts">
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<div
	class="flex w-fit min-w-0 items-center gap-2xs overflow-x-auto rounded-sm border border-background-canvas bg-background-canvas px-sm py-2xs whitespace-nowrap"
>
	{@render children()}
</div>
