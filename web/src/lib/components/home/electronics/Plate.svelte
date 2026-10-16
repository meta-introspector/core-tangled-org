<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Insert } from "#lib/components/home/electronics/insert.svelte.ts";

	interface Props {
		insert: Insert;
		labels: { insert: string; eject: string };
		svg?: SVGSVGElement;
		size?: number;
		class?: string;
		children: Snippet;
	}

	let {
		insert,
		labels,
		svg = $bindable(),
		size = 680,
		class: className = "",
		children
	}: Props = $props();
</script>

<button
	type="button"
	class="block size-full cursor-pointer rounded-3xl focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-border-focus {className}"
	aria-pressed={insert.inserted}
	aria-busy={insert.moving}
	aria-label={insert.inserted ? labels.eject : labels.insert}
	onclick={insert.toggle}
>
	<svg
		bind:this={svg}
		viewBox="0 0 {size} {size}"
		class="size-full overflow-visible"
		stroke-linejoin="round"
		stroke-linecap="round"
		aria-hidden="true"
	>
		{@render children()}
	</svg>
</button>
