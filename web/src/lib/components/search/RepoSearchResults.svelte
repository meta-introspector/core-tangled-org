<script module lang="ts">
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { switchableListClass } from "#lib/components/profile/PagedList.svelte";

	/** results stay separate cards in both views; the skeleton uses this too */
	export const repoResultsListClass = () =>
		listView.current === "cards"
			? switchableListClass.cards
			: "list-morph flex flex-col gap-sm";
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import {
		createOffsetPager,
		discoveredPageCount,
		pageCount
	} from "#lib/components/profile/pagination.svelte.ts";
	import { repoKey } from "#lib/components/profile/types.ts";
	import {
		REPO_SEARCH_LIMIT,
		searchRepos,
		type RepoSearchPage
	} from "#lib/components/search/repoSearch.ts";
	import { pluralize } from "#lib/format.ts";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";

	interface Props {
		query: string;
		initialPage: number;
		initial: RepoSearchPage;
	}

	let { query, initialPage, initial }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial.items })),
		REPO_SEARCH_LIMIT,
		async (offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			const outcome = await searchRepos(ctx, {
				q: query.trim(),
				viewerDid: auth.currentDid ?? undefined,
				offset
			});
			if (!outcome.result) throw new Error(outcome.error);
			return outcome.result.items;
		}
	);
	const total = $derived(initial.total);
	const pages = $derived(
		total === undefined
			? discoveredPageCount(pager.state.page, pager.hasNext)
			: pageCount(total, REPO_SEARCH_LIMIT)
	);
</script>

<PagedList
	{pager}
	{pages}
	{total}
	title={total ? pluralize(total, "result", "results") : undefined}
	switchable
	listClass={repoResultsListClass()}
	rowCapture={repoRepocardWithStarButton}
	key={repoKey}
	emptyMessage={`No repositories match "${query}".`}
>
	{#snippet row(repo)}
		<RepoCard {repo} uniformHeight layout={listView.current === "cards" ? "card" : "row"} />
	{/snippet}
</PagedList>
