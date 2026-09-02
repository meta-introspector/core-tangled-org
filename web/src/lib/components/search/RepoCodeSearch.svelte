<script lang="ts">
	import type { Did } from "@atcute/lexicons";
	import { untrack } from "svelte";
	import { replaceState } from "$app/navigation";
	import { resolve } from "$app/paths";
	import SearchCode from "$icon/search-code";
	import X from "$icon/x";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorBox from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import FileMatch from "$lib/components/search/FileMatch.svelte";
	import { createCodeSearch } from "$lib/components/search/codeSearch.svelte";

	// NOTE: we do full service-auth round trip for every search. Thus we have super long debounce
	const DEBOUNCE_MS = 800;
	const HINT = "rounded-sm bg-background-subtle px-1 py-0.5 typography-monospace-small";

	interface Props {
		ownerHandle: string;
		repoName: string;
		repoDid?: string;
		query: string;
	}

	let { ownerHandle, repoName, repoDid, query }: Props = $props();

	const auth = getAuth();

	let draft = $state(untrack(() => query));
	let committed = $state(untrack(() => query));

	$effect(() => {
		draft = query;
		committed = query;
	});

	$effect(() => {
		const next = draft.trim();
		if (next === committed) return;
		const timer = setTimeout(() => {
			committed = next;
			replaceState(searchHref(next), {});
		}, DEBOUNCE_MS);
		return () => clearTimeout(timer);
	});

	const search = createCodeSearch({
		query: () => committed,
		repo: () => repoDid as Did | undefined
	});

	const signedIn = $derived(Boolean(auth.currentDid));
	const base = $derived(`/${ownerHandle}/${repoName}`);
	const searchHref = (q: string) =>
		resolve(`${base}/search${q ? `?q=${encodeURIComponent(q)}` : ""}` as "/");
	const loginHref = $derived(resolve(loginWithReturn(searchHref(committed)) as "/login"));
</script>

<svelte:head>
	<title>Search &middot; {ownerHandle}/{repoName} &middot; Tangled</title>
</svelte:head>

<TabPanel class="flex flex-col gap-4">
	<div class="relative">
		<Input
			class="w-full pr-9"
			type="text"
			name="q"
			bind:value={draft}
			placeholder="Find files or code..."
			aria-label="Search this repository"
			iconLeft={SearchCode}
			autofocus
		/>
		{#if draft}
			<button
				type="button"
				onclick={() => (draft = "")}
				aria-label="Clear search"
				class="absolute top-1/2 right-3 -translate-y-1/2 text-foreground-subtle hover:text-foreground-default"
			>
				<X class="size-4" aria-hidden="true" />
			</button>
		{/if}
	</div>

	{#if !signedIn}
		<EmptyState message="Code search needs an account.">
			<a href={loginHref} class="underline">Login</a>
		</EmptyState>
	{:else if !repoDid}
		<EmptyState message="This repository has no DID to search by." />
	{:else if !committed}
		<EmptyState message="Enter a search term to find files or code in this repository.">
			<span>
				Narrow it with <code class={HINT}>lang:go</code>,
				<code class={HINT}>file:readme</code>, or
				<code class={HINT}>case:yes</code>.
			</span>
		</EmptyState>
	{:else if search.loading}
		<div class="flex justify-center p-12 text-foreground-subtle">
			<Spinner class="size-6" />
		</div>
	{:else if search.error}
		<ErrorBox label={search.error} />
	{:else}
		<div class="grid grid-cols-1 gap-4">
			{#each search.results as result (`${result.repo.did}/${result.path}`)}
				<FileMatch {result} />
			{:else}
				<EmptyState message="No results found." />
			{/each}
		</div>
	{/if}
</TabPanel>
