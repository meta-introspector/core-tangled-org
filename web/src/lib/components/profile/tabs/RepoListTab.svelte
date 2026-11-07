<script lang="ts">
	import { untrack } from "svelte";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import RepoSearchForm from "#lib/components/profile/RepoSearchForm.svelte";
	import {
		createOffsetPager,
		discoveredPageCount,
		pageCount
	} from "#lib/components/profile/pagination.svelte.ts";
	import { PROFILE_PAGE_LIMIT, fetchReposPage } from "#lib/components/profile/pages.ts";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";
	import { repoKey, type RepoCardData } from "#lib/components/profile/types.ts";

	interface Props {
		initialPage: number;
		initial: RepoCardData[];
		total: number;
		did: string;
		handle: string;
	}

	let { initialPage, initial, total, did, handle }: Props = $props();

	const auth = getAuth();

	const searchQuery = $derived(page.url.searchParams.get("q") ?? "");
	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial })),
		PROFILE_PAGE_LIMIT,
		(offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			return fetchReposPage(ctx, {
				did,
				handle,
				viewerDid: auth.currentDid ?? undefined,
				q: searchQuery || undefined,
				offset
			}).then((p) => p.items);
		}
	);
	// search doesn't return a total count
	const listed = $derived(searchQuery ? undefined : total);
	const pages = $derived(
		searchQuery
			? discoveredPageCount(pager.state.page, pager.hasNext)
			: pageCount(total, PROFILE_PAGE_LIMIT)
	);
</script>

<PagedList
	{pager}
	{pages}
	total={listed}
	title="Repositories"
	switchable
	rowCapture={repoRepocardWithStarButton}
	key={repoKey}
	emptyMessage={searchQuery
		? `No repositories match "${searchQuery}".`
		: "No repositories found."}
>
	{#snippet header()}
		<RepoSearchForm />
	{/snippet}
	{#snippet row(repo)}
		{@const cards = listView.current === "cards"}
		<RepoCard
			{repo}
			showOwner={false}
			uniformHeight
			layout={cards ? "card" : "row"}
			border={cards}
			background={cards}
			class={cards ? undefined : "rounded-none"}
		/>
	{/snippet}
</PagedList>
