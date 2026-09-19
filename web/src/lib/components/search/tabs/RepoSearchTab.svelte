<script lang="ts">
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import SearchBar from "$lib/components/search/SearchBar.svelte";
	import SearchSidebar from "$lib/components/search/SearchSidebar.svelte";
	import { searchUrl } from "$lib/components/search/SearchTabs.svelte";

	let { query }: { query: string } = $props();

	let draft = $derived(query);
</script>

<svelte:head>
	<title>Search &middot; Tangled</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-page flex-col gap-md px-md py-2xl">
	<h1 class="mb-md px-xs typography-heading-3 font-semibold">Search</h1>
	<div class="grid grid-cols-1 gap-md px-xs md:grid-cols-4">
		<div class="col-span-1 space-y-md md:col-span-3">
			<SearchBar type="repo" bind:query={draft} placeholder="Search repositories..." />

			<EmptyState message="Repository search is coming soon.">
				<a href={searchUrl("code", draft)} class="underline">Search code instead</a>
			</EmptyState>
		</div>

		<SearchSidebar bind:query={draft} active="repo" />
	</div>
</div>
