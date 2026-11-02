<script lang="ts">
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import PagedListSkeleton from "#lib/components/profile/PagedListSkeleton.svelte";
	import { goto } from "$app/navigation";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";
	import { searchUrl } from "#lib/components/search/SearchTabs.svelte";
	import { REPO_DIALECT } from "#lib/repoQuery.ts";
	import SearchLayout from "#lib/components/search/SearchLayout.svelte";
	import QueryToken from "#lib/components/search/QueryToken.svelte";
	import RepoSearchResults, {
		repoResultsListClass
	} from "#lib/components/search/RepoSearchResults.svelte";
	import type { RepoSearchOutcome } from "#lib/components/search/repoSearch.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { repo } from "#lib/components/repo/RepoCard.samples.ts";

	interface Props {
		query: string;
		page: number;
		results: RepoSearchOutcome | Promise<RepoSearchOutcome> | null;
	}

	let { query, page, results }: Props = $props();

	let draft = $derived(query);
</script>

<svelte:head>
	<title>Search &middot; Tangled</title>
</svelte:head>

{#snippet skeleton()}
	<PagedListSkeleton rows={6} switchable listClass={repoResultsListClass()}>
		{#snippet row()}
			<RepoCard {repo} uniformHeight layout={listView.current === "cards" ? "card" : "row"} />
		{/snippet}
	</PagedListSkeleton>
{/snippet}

<SearchLayout title="Search" query={draft} active="repo">
	{#snippet bar()}
		<form method="GET" class="flex w-full" role="search">
			<input type="hidden" name="type" value="repo" />
			<TicketQueryInput
				bind:value={draft}
				label="Search repositories"
				placeholder="Search repositories..."
				dialect={REPO_DIALECT}
				onclear={() => void goto(searchUrl("repo", ""), { reset: false })}
			/>
		</form>
	{/snippet}

	{#if results}
		<Pending key={results} {skeleton}>
			{@const outcome = await results}
			{#if outcome.result}
				<RepoSearchResults {query} initialPage={page} initial={outcome.result} />
			{:else}
				<EmptyState message={outcome.error} />
			{/if}
		</Pending>
	{:else}
		<EmptyState
			message="Search repositories by name, description, topic or website."
			messageDirection="vertical"
			class="px-md text-center md:px-4xl"
		>
			<span>
				Narrow it down with <QueryToken>language:Rust</QueryToken> or
				<QueryToken>author:handle</QueryToken>.
			</span>
		</EmptyState>
	{/if}
</SearchLayout>
