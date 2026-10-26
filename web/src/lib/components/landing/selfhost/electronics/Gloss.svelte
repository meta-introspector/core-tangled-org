<svelte:options namespace="svg" />

<script lang="ts" module>
	import { createContext } from "svelte";

	export const [glintOf, setGlint] = createContext<string>();
</script>

<script lang="ts">
	interface Props {
		d: string;
		width?: number;
	}

	let { d, width }: Props = $props();

	const glint = glintOf();
</script>

<g class="sh-glint" fill="none" stroke="url(#{glint}-glint)">
	<path {d} stroke-width={width === undefined ? 3 : width * 2.4} filter="url(#{glint}-glow)" />
	<path {d} stroke-width={width} />
</g>
