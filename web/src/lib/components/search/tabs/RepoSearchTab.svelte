<script lang="ts">
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import PagedListSkeleton from "#lib/components/profile/PagedListSkeleton.svelte";
	import { goto } from "$app/navigation";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";
	import { searchUrl } from "#lib/components/search/SearchTabs.svelte";
	import { REPO_DIALECT } from "#lib/repoQuery.ts";
	import SearchSidebar from "#lib/components/search/SearchSidebar.svelte";
	import RepoSearchResults from "#lib/components/search/RepoSearchResults.svelte";
	import type { RepoSearchOutcome } from "#lib/components/search/repoSearch.ts";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";

	interface Props {
		query: string;
		results: RepoSearchOutcome | Promise<RepoSearchOutcome> | null;
	}

	let { query, results }: Props = $props();

	let draft = $derived(query);

	const HINT = "rounded-md bg-background-inset px-2xs py-3xs typography-monospace-small";
</script>

<svelte:head>
	<title>Search &middot; Tangled</title>
</svelte:head>

{#snippet skeleton()}
	<PagedListSkeleton
		title="Repositories"
		rowCapture={repoRepocardWithStarButton}
		rows={6}
		switchable
	/>
{/snippet}

<div class="mx-auto flex w-full max-w-page flex-col gap-md px-md py-2xl">
	<h1 class="mb-md px-xs typography-heading-3 font-semibold">Search</h1>
	<div class="grid grid-cols-1 gap-md px-xs md:grid-cols-4">
		<div class="col-span-1 space-y-md md:col-span-3">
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

			{#if results}
				<Pending key={results} {skeleton}>
					{@const outcome = await results}
					{#if outcome.result}
						<RepoSearchResults {query} initial={outcome.result} />
					{:else}
						<EmptyState message={outcome.error} />
					{/if}
				</Pending>
			{:else}
				<EmptyState
					message="Search repositories by name, description, topic or website."
					messageDirection="vertical"
				>
					<span>
						Narrow it down with <code class={HINT}>language:Rust</code> or
						<code class={HINT}>author:handle</code>.
					</span>
				</EmptyState>
			{/if}
		</div>

		<SearchSidebar bind:query={draft} active="repo" />
	</div>
</div>
