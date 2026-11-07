<script lang="ts">
	import CodeSearchView from "#lib/components/search/CodeSearchView.svelte";
	import type { CodeSearchSnapshot } from "#lib/components/search/codeSearch.svelte.ts";

	interface Props {
		query: string;
	}

	let { query }: Props = $props();

	let view = $state<CodeSearchView>();

	// passed up to the route page's snapshot, so Back restores the loaded results
	export const snapshot = {
		capture: (): CodeSearchSnapshot | null => view?.snapshot.capture() ?? null,
		restore: (saved: CodeSearchSnapshot | null) => view?.snapshot.restore(saved)
	};
</script>

<CodeSearchView bind:this={view} {query} />
