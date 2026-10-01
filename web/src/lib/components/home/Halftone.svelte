<script lang="ts">
	import { ElementSize } from "runed";
	import { PITCH, halftone } from "$lib/components/home/halftone";

	interface Props {
		fade: "down" | "up";
		class?: string;
	}

	let { fade, class: className = "" }: Props = $props();

	const RADIUS = { min: PITCH * 0.04, max: PITCH * 0.1 };

	let root = $state<HTMLDivElement>();
	const size = new ElementSize(() => root);

	const dots = $derived(
		halftone(size.width, size.height, (_, y) => {
			const t = fade === "down" ? 1 - y / size.height : y / size.height;
			return t > 0 ? RADIUS.min + (RADIUS.max - RADIUS.min) * t : 0;
		})
	);
</script>

<div
	bind:this={root}
	class={[
		"pointer-events-none absolute opacity-35",
		fade === "down" ? "mask-b-from-10% mask-b-to-90%" : "mask-t-from-10% mask-t-to-90%",
		className
	]}
	aria-hidden="true"
>
	<svg width={size.width} height={size.height} class="block">
		<path d={dots} class="fill-border-strong" />
	</svg>
</div>
