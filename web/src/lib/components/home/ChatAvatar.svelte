<script lang="ts">
	import { backOut } from "svelte/easing";
	import { prefersReducedMotion } from "svelte/motion";
	import { scale } from "svelte/transition";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import Avatar from "#lib/components/ui/Avatar.svelte";

	interface Props {
		handle: string;
		badge?: Component<SvelteHTMLElements["svg"]>;
	}

	let { handle, badge: Badge }: Props = $props();
</script>

<span class="relative inline-flex size-8 shrink-0">
	<Avatar {handle} size="full" pixels={32} />
	{#if Badge}
		<span
			class="pointer-events-none absolute -right-0.5 -bottom-0.5 size-4"
			in:scale={{
				start: 0.2,
				duration: prefersReducedMotion.current ? 0 : 420,
				easing: backOut
			}}
		>
			<Badge class="size-full" aria-hidden="true" />
		</span>
	{/if}
</span>
