<script lang="ts">
	import type { Snapshot } from "@sveltejs/kit";
	import CodeSearchTab from "#lib/components/search/tabs/CodeSearchTab.svelte";
	import RepoSearchTab from "#lib/components/search/tabs/RepoSearchTab.svelte";
	import type { CodeSearchSnapshot } from "#lib/components/search/codeSearch.svelte.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	let codeTab = $state<CodeSearchTab>();

	// code results load in the browser page by page; Back brings the loaded pages back
	export const snapshot: Snapshot<CodeSearchSnapshot | null> = {
		capture: () => codeTab?.snapshot.capture() ?? null,
		restore: (saved) => codeTab?.snapshot.restore(saved)
	};
</script>

{#if data.type === "code"}
	<CodeSearchTab bind:this={codeTab} query={data.query} />
{:else}
	<RepoSearchTab query={data.query} page={data.page} results={data.repos} />
{/if}
