<script lang="ts">
	import type { Did } from "@atcute/lexicons";
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorBox from "$lib/components/ui/Error.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import SearchBar from "$lib/components/search/SearchBar.svelte";
	import SearchSidebar from "$lib/components/search/SearchSidebar.svelte";
	import CodeResultCard from "$lib/components/search/CodeResultCard.svelte";
	import FileMatch from "$lib/components/search/FileMatch.svelte";
	import { searchUrl } from "$lib/components/search/SearchTabs.svelte";
	import { matchCount } from "$lib/components/search/chunks";
	import { createCodeSearch } from "$lib/components/search/codeSearch.svelte";

	const HINT = "rounded-sm bg-background-subtle px-1 py-0.5 typography-monospace-small";

	export interface RepoScope {
		ownerHandle: string;
		repoName: string;
		repoDid?: string;
	}

	interface Props {
		query: string;
		repo?: RepoScope;
	}

	let { query, repo }: Props = $props();

	const auth = getAuth();
	const search = createCodeSearch({
		query: () => query,
		repo: () => repo?.repoDid as Did | undefined
	});

	// eslint-disable-next-line svelte/prefer-writable-derived -- draft is two-way bound to search input
	let draft = $state(query);

	$effect(() => {
		draft = query;
	});

	const signedIn = $derived(Boolean(auth.currentDid));

	const loginHref = $derived(
		resolve(
			loginWithReturn(
				repo
					? (`/${repo.ownerHandle}/${repo.repoName}/search${query ? `?q=${encodeURIComponent(query)}` : ""}` as "/")
					: (searchUrl("code", query) as "/")
			) as "/login"
		)
	);

	const matches = $derived(
		search.results.reduce((n, r) => n + matchCount(r.chunks ?? []) + (r.ranges?.length ?? 0), 0)
	);
</script>

<svelte:head>
	{#if repo}
		<title>Search &middot; {repo.ownerHandle}/{repo.repoName} &middot; Tangled</title>
	{:else}
		<title>Code Search &middot; Tangled</title>
	{/if}
</svelte:head>

{#snippet resultsList()}
	{#if !signedIn}
		<EmptyState message="Code search needs an account.">
			<a href={loginHref} class="underline">Login</a>
		</EmptyState>
	{:else if repo && !repo.repoDid}
		<EmptyState message="This repository has no DID to search by." />
	{:else if !query}
		{#if repo}
			<EmptyState message="Enter a search term to find files or code in this repository.">
				<span>
					Narrow it with <code class={HINT}>lang:go</code>,
					<code class={HINT}>file:readme</code>, or
					<code class={HINT}>case:yes</code>.
				</span>
			</EmptyState>
		{:else}
			<EmptyState message="Enter a query to search code." />
		{/if}
	{:else if search.loading}
		<div class="flex justify-center p-12 text-foreground-subtle">
			<Spinner class="size-6" />
		</div>
	{:else if search.error}
		<ErrorBox label={search.error} />
	{:else}
		<div class="grid grid-cols-1 gap-4">
			{#each search.results as result (`${result.repo.did}/${result.commit}/${result.path}`)}
				{#if repo}
					<FileMatch {result} />
				{:else}
					<CodeResultCard {result} />
				{/if}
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
{/snippet}

{#snippet matchSummary()}
	{#if matches > 0}
		<div class="border-t border-border-default py-2 text-xs text-foreground-muted">
			Found {matches}
			{matches === 1 ? "match" : "matches"} in {search.results.length}
			{search.results.length === 1 ? "file" : "files"}
		</div>
	{/if}
{/snippet}

{#if repo}
	<TabPanel class="flex flex-col gap-4">
		<SearchBar type="code" bind:query={draft} placeholder="Find files or code..." mono />
		{@render resultsList()}
	</TabPanel>
{:else}
	<div class="mx-auto flex w-full max-w-5xl flex-col gap-4 px-4 py-8">
		<h1 class="mb-4 px-2 text-2xl font-semibold">Code Search</h1>
		<div class="grid grid-cols-1 gap-4 px-2 md:grid-cols-4">
			<div class="col-span-1 space-y-4 md:col-span-3">
				<SearchBar type="code" bind:query={draft} placeholder="Search code..." mono />
				{@render resultsList()}
			</div>

			<SearchSidebar bind:query={draft} active="code">
				{@render matchSummary()}
			</SearchSidebar>
		</div>
	</div>
{/if}
