<svelte:options namespace="svg" />

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Prism } from "#lib/components/home/electronics/iso.ts";

	interface Props {
		shape: Prism;
		class?: string;
		children?: Snippet;
	}

	let { shape, class: className = "fill-background-canvas", children }: Props = $props();
</script>

<path d={shape.fill} class={className} stroke="none" />
{@render children?.()}
<path d={shape.top} fill="none" />
<path d={shape.side} fill="none" />
