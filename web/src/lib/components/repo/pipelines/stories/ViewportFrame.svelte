<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		/** the height the page hands its panes */
		height?: string;
		children: Snippet;
	}

	let { height = "70dvh", children }: Props = $props();
</script>

<div class="flex flex-col p-xs" style="height: {height}">
	{@render children()}
</div>
