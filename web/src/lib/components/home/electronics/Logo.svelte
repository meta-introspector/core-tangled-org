<svelte:options namespace="svg" />

<script lang="ts">
	import { DOLLY } from "#lib/components/home/dolly.ts";

	interface Props {
		transform: string;
	}

	let { transform }: Props = $props();
</script>

<path d={DOLLY} {transform} class="fill-drawing-accent-edge" stroke="none" />
