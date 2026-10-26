<svelte:options namespace="svg" />

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Prism } from "#lib/components/landing/selfhost/electronics/iso.ts";
	import Gloss, { glintOf } from "#lib/components/landing/selfhost/electronics/Gloss.svelte";

	interface Props {
		shape: Prism;
		/** The top face's fill; the walls take `side`. */
		class?: string;
		side?: string;
		children?: Snippet;
	}

	let { shape, class: className = "sh-top", side = "sh-side", children }: Props = $props();

	const glint = glintOf();
	const outline = $derived(`${shape.top} ${shape.side}`);
</script>

<path d={shape.fill} class={className} stroke="none" />
<path d={shape.band} class={side} stroke="none" />
{@render children?.()}
<path d={shape.fill} fill="url(#{glint}-sheen)" stroke="none" />
<path d={shape.top} fill="none" />
<path d={shape.side} fill="none" />
<Gloss d={outline} />
