<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import StringCard from "#lib/components/profile/StringCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { createOffsetPager, pageCount } from "#lib/components/profile/pagination.svelte.ts";
	import { PROFILE_PAGE_LIMIT, fetchStarredPage } from "#lib/components/profile/pages.ts";
	import repoRepocardWithStarButton from "#lib/bones/repo-repocard--with-star-button.bones.json";
	import type { StarData } from "#lib/components/profile/types.ts";

	interface Props {
		initialPage: number;
		initial: StarData[];
		total: number;
		did: string;
	}

	let { initialPage, initial, total, did }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial })),
		PROFILE_PAGE_LIMIT,
		(offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			return fetchStarredPage(ctx, {
				did,
				viewerDid: auth.currentDid ?? undefined,
				offset
			}).then((p) => p.items);
		}
	);
	const pages = $derived(pageCount(total, PROFILE_PAGE_LIMIT));
</script>

<PagedList
	{pager}
	{pages}
	{total}
	title="Starred"
	switchable
	emptyMessage="No stars yet."
	rowCapture={repoRepocardWithStarButton}
	key={(star) => star.uri}
>
	{#snippet row(star)}
		{#if star.kind === "repo"}
			<RepoCard
				repo={star.repo}
				uniformHeight
				layout={listView.current === "cards" ? "card" : "row"}
			/>
		{:else}
			<StringCard
				entry={star.string}
				layout={listView.current === "cards" ? "card" : "row"}
			/>
		{/if}
	{/snippet}
</PagedList>
