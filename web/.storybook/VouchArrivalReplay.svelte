<script lang="ts">
	import type { Snippet } from "svelte";
	import type { NetworkVouchItem } from "#lib/api/graph.ts";

	interface Props {
		vouches: readonly NetworkVouchItem[];
		delay?: number;
		children: Snippet<[{ preview: readonly NetworkVouchItem[] }]>;
	}

	let { vouches, delay = 600, children }: Props = $props();

	let preview = $state.raw<readonly NetworkVouchItem[]>([]);

	$effect(() => {
		const settled = vouches;
		preview = [];
		const timer = setTimeout(() => (preview = settled), delay);
		return () => clearTimeout(timer);
	});
</script>

{@render children({ preview })}
