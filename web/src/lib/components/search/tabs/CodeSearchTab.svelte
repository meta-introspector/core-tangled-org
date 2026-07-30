<script lang="ts">
	import { resolve } from "$app/paths";
	import { createBobbinClient, type BobbinContext } from "$lib/api/client";
	import type { FileResult } from "$lib/api/lexicons/types/org/tangled/temp/search/searchCode";
	import { errorMessage } from "$lib/api/load";
	import { searchCode } from "$lib/api/search";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorBox from "$lib/components/ui/Error.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import CodeResultCard from "../CodeResultCard.svelte";
	import SearchBar from "../SearchBar.svelte";
	import SearchSidebar from "../SearchSidebar.svelte";
	import { searchUrl } from "../SearchTabs.svelte";
	import { matchCount } from "../chunks";

	const PAGE_LIMIT = 50;

	interface Props {
		/** the committed query from the url, not the search box's draft value */
		query: string;
	}

	let { query }: Props = $props();

	const auth = getAuth();

	let results = $state<FileResult[]>([]);
	let cursor = $state<string | undefined>(undefined);
	let requesting = $state(false);
	let loadingMore = $state(false);
	// a first-page failure replaces the list; a paging failure sits under it, so the
	// results already on screen survive
	let error = $state<string | null>(null);
	let moreError = $state<string | null>(null);

	let session: { ctx: BobbinContext; q: string; signal: AbortSignal } | null = null;

	const signedIn = $derived(auth.currentDid !== null);
	const waitingForAgent = $derived(signedIn && auth.agent === null);
	const loading = $derived(requesting || (waitingForAgent && query.trim() !== ""));

	$effect(() => {
		const q = query.trim();
		const agent = auth.agent;

		if (!q || !agent) {
			session = null;
			results = [];
			cursor = undefined;
			requesting = false;
			loadingMore = false;
			error = null;
			moreError = null;
			return;
		}

		const controller = new AbortController();
		const { signal } = controller;
		const scope = { ctx: createBobbinClient({ serviceUrl: auth.bobbinUrl, agent }), q, signal };
		session = scope;

		results = [];
		cursor = undefined;
		requesting = true;
		loadingMore = false;
		error = null;
		moreError = null;

		searchCode(scope.ctx, { q, limit: PAGE_LIMIT }, { signal })
			.then((found) => {
				if (signal.aborted) return;
				results = found.results;
				cursor = found.cursor;
			})
			.catch((cause: unknown) => {
				if (signal.aborted) return;
				results = [];
				error = errorMessage(cause, "Could not search code.");
			})
			.finally(() => {
				if (signal.aborted) return;
				requesting = false;
			});

		return () => controller.abort();
	});

	const loadMore = async () => {
		const scope = session;
		if (!scope || !cursor || loadingMore) return;

		loadingMore = true;
		moreError = null;
		try {
			const found = await searchCode(
				scope.ctx,
				{ q: scope.q, limit: PAGE_LIMIT, cursor },
				{ signal: scope.signal }
			);
			if (scope.signal.aborted) return;
			results.push(...found.results);
			cursor = found.cursor;
		} catch (cause: unknown) {
			if (scope.signal.aborted) return;
			moreError = errorMessage(cause, "Could not load more results.");
		} finally {
			if (!scope.signal.aborted) loadingMore = false;
		}
	};

	let draft = $derived(query);
	const loginHref = $derived(resolve(loginWithReturn(searchUrl("code", query)) as "/login"));
	// a filename match has no chunks, so its path ranges are what it contributes
	const matches = $derived(
		results.reduce((n, r) => n + matchCount(r.chunks ?? []) + (r.ranges?.length ?? 0), 0)
	);
</script>

<svelte:head>
	<title>Code Search &middot; Tangled</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-screen-lg flex-col gap-4 px-4 py-8">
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
			{:else if loading}
				<div class="flex justify-center p-12 text-foreground-subtle">
					<Spinner class="size-6" />
				</div>
			{:else if error}
				<ErrorBox label={error} />
			{:else}
				<div class="grid grid-cols-1 gap-4">
					{#each results as result (`${result.repo.did}/${result.path}`)}
						<CodeResultCard {result} />
					{:else}
						<EmptyState message="No results found." />
					{/each}
				</div>

				{#if moreError}
					<ErrorBox label={moreError} />
				{/if}

				{#if cursor}
					<Button onclick={loadMore} loading={loadingMore} disabled={loadingMore} class="w-full">
						Load more
					</Button>
				{/if}
			{/if}
		</div>

		<SearchSidebar bind:query={draft} active="code">
			{#if matches > 0}
				<div class="border-t border-border-default py-2 text-xs text-foreground-muted">
					Found {matches}
					{matches === 1 ? "match" : "matches"} in {results.length}
					{results.length === 1 ? "file" : "files"}
				</div>
			{/if}
		</SearchSidebar>
	</div>
</div>
