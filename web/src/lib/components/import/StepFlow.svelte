<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		children: Snippet;
	}

	let { children }: Props = $props();
</script>

<div class="relative flex flex-col gap-8">
	<span aria-hidden="true" class="absolute inset-y-3 left-[11px] w-px bg-border-default"></span>
	{@render children()}
</div>
