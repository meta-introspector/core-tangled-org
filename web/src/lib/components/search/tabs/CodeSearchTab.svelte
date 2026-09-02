<script lang="ts">
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorBox from "$lib/components/ui/Error.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import CodeResultCard from "$lib/components/search/CodeResultCard.svelte";
	import SearchBar from "$lib/components/search/SearchBar.svelte";
	import SearchSidebar from "$lib/components/search/SearchSidebar.svelte";
	import { searchUrl } from "$lib/components/search/SearchTabs.svelte";
	import { matchCount } from "$lib/components/search/chunks";
	import { createCodeSearch } from "$lib/components/search/codeSearch.svelte";

	interface Props {
		/** the committed query from the url */
		query: string;
	}

	let { query }: Props = $props();

	const auth = getAuth();
	const search = createCodeSearch({ query: () => query });

	let draft = $derived(query);
	const signedIn = $derived(Boolean(auth.currentDid));
	const loginHref = $derived(resolve(loginWithReturn(searchUrl("code", query)) as "/login"));
	const matches = $derived(
		search.results.reduce((n, r) => n + matchCount(r.chunks ?? []) + (r.ranges?.length ?? 0), 0)
	);
</script>

<svelte:head>
	<title>Code Search &middot; Tangled</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-4 px-4 py-8">
	<h1 class="mb-4 px-2 text-2xl font-semibold">Code Search</h1>
	<div class="grid grid-cols-1 gap-4 px-2 md:grid-cols-4">
		<div class="col-span-1 space-y-4 md:col-span-3">
			<SearchBar type="code" bind:query={draft} placeholder="Search code..." mono />

			{#if !signedIn}
				<EmptyState message="Code search needs an account.">
					<a href={loginHref} class="underline">Login</a>
				</EmptyState>
			{:else if !query}
				<EmptyState message="Enter a query to search code." />
			{:else if search.loading}
				<div class="flex justify-center p-12 text-foreground-subtle">
					<Spinner class="size-6" />
				</div>
			{:else if search.error}
				<ErrorBox label={search.error} />
			{:else}
				<div class="grid grid-cols-1 gap-4">
					{#each search.results as result (`${result.repo.did}/${result.path}`)}
						<CodeResultCard {result} />
					{:else}
						<EmptyState message="No results found." />
					{/each}
				</div>

				{#if search.moreError}
					<ErrorBox label={search.moreError} />
				{/if}

				{#if search.cursor}
					<Button
						onclick={search.loadMore}
						loading={search.loadingMore}
						disabled={search.loadingMore}
						class="w-full"
					>
						Load more
					</Button>
				{/if}
			{/if}
		</div>

		<SearchSidebar bind:query={draft} active="code">
			{#if matches > 0}
				<div class="border-t border-border-default py-2 text-xs text-foreground-muted">
					Found {matches}
					{matches === 1 ? "match" : "matches"} in {search.results.length}
					{search.results.length === 1 ? "file" : "files"}
				</div>
			{/if}
		</SearchSidebar>
	</div>
</div>
