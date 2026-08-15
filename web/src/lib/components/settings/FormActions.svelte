<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		/** the `start` prop holds a high-risk action away from the confirm and cancel
		 *  buttons, as the avatar screen does for its "Remove avatar" button */
		start?: Snippet;
		children: Snippet;
	}

	let { start, children }: Props = $props();
</script>

<div class="flex w-full items-start gap-2 {start ? 'justify-between' : 'justify-end'}">
	{#if start}
		<div class="flex items-center gap-2">{@render start()}</div>
	{/if}
	<div class="flex items-center gap-2">{@render children()}</div>
</div>
