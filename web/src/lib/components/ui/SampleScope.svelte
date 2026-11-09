<script lang="ts">
	import { untrack, type Snippet } from "svelte";
	import { isSample, setSample } from "#lib/components/ui/sample.ts";

	let { sample, children }: { sample: boolean; children: Snippet } = $props();

	setSample(isSample() || untrack(() => sample));
</script>

{@render children()}
