<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import StringCard from "#lib/components/profile/StringCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { createOffsetPager, pageCount } from "#lib/components/profile/pagination.svelte.ts";
	import {
		PROFILE_PAGE_LIMIT,
		fetchStarredPage,
		type StarredPage
	} from "#lib/components/profile/pages.ts";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";

	interface Props {
		initialPage: number;
		initial: StarredPage;
		total: number;
		did: string;
	}

	let { initialPage, initial, total, did }: Props = $props();

	const auth = getAuth();

	let dropped = $state(untrack(() => initial.dropped));

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial.items })),
		PROFILE_PAGE_LIMIT,
		async (offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			const page = await fetchStarredPage(ctx, {
				did,
				viewerDid: auth.currentDid ?? undefined,
				page: offset / PROFILE_PAGE_LIMIT + 1,
				total
			});
			dropped = Math.max(dropped, page.dropped);
			return page.items;
		}
	);
	const listed = $derived(Math.max(total - dropped, 0));
	const pages = $derived(pageCount(listed, PROFILE_PAGE_LIMIT));
</script>

<PagedList
	{pager}
	{pages}
	total={listed}
	title="Starred"
	switchable
	emptyMessage="No stars yet."
	rowCapture={repoRepocardWithStarButton}
	key={(star) => star.uri}
>
	{#snippet row(star)}
		{@const cards = listView.current === "cards"}
		{#if star.kind === "repo"}
			<RepoCard
				repo={star.repo}
				uniformHeight
				layout={cards ? "card" : "row"}
				border={cards}
				background={cards}
				class={cards ? undefined : "rounded-none"}
			/>
		{:else}
			<StringCard
				entry={star.string}
				layout={cards ? "card" : "row"}
				rounded={cards}
				border={cards}
				background={cards}
			/>
		{/if}
	{/snippet}
</PagedList>
