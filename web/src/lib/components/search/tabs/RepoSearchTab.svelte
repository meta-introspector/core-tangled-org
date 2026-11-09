<script lang="ts">
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { goto } from "$app/navigation";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";
	import { searchUrl } from "#lib/components/search/SearchTabs.svelte";
	import { REPO_DIALECT } from "#lib/repoQuery.ts";
	import SearchLayout from "#lib/components/search/SearchLayout.svelte";
	import QueryToken from "#lib/components/search/QueryToken.svelte";
	import RepoSearchResults from "#lib/components/search/RepoSearchResults.svelte";
	import type { RepoSearchOutcome } from "#lib/components/search/repoSearch.ts";
	import { searchOutcome } from "#lib/components/search/tabs/RepoSearchTab.samples.ts";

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
		<Skeleton
			data={results}
			sample={searchOutcome}
			label="Loading repositories"
			errorMessage={rethrow}
		>
			{#snippet children(outcome)}
				{#if outcome.result}
					{#key outcome}
						<RepoSearchResults {query} initialPage={page} initial={outcome.result} />
					{/key}
				{:else}
					<EmptyState message={outcome.error} />
				{/if}
			{/snippet}
		</Skeleton>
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
