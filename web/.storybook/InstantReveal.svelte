<script lang="ts">
	import type { Snippet } from "svelte";
	import { instant } from "skullet";
	import { SkulletProvider } from "skullet/svelte";
	import { skeletonTheme } from "#lib/skeletonTheme.ts";

	let { children }: { children: Snippet } = $props();
</script>

<SkulletProvider mode="system" theme={skeletonTheme} reveal={instant}>
	{@render children()}
</SkulletProvider>
