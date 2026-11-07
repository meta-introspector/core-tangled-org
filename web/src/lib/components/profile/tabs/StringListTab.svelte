<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import StringCard from "#lib/components/profile/StringCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { createOffsetPager, pageCount } from "#lib/components/profile/pagination.svelte.ts";
	import { PROFILE_PAGE_LIMIT, fetchStringsPage } from "#lib/components/profile/pages.ts";
	import profileStringcardDefault from "#lib/bones/profile-stringcard--default.bones.json";
	import type { StringCardData } from "#lib/components/profile/types.ts";

	interface Props {
		initialPage: number;
		initial: StringCardData[];
		total: number;
		did: string;
		handle: string;
	}

	let { initialPage, initial, total, did, handle }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial })),
		PROFILE_PAGE_LIMIT,
		(offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			return fetchStringsPage(ctx, { did, handle, offset }).then((p) => p.items);
		}
	);
	const pages = $derived(pageCount(total, PROFILE_PAGE_LIMIT));
</script>

<PagedList
	{pager}
	{pages}
	{total}
	title="Strings"
	switchable
	emptyMessage="No strings yet."
	rowCapture={profileStringcardDefault}
	key={(entry) => entry.rkey}
>
	{#snippet row(entry)}
		{@const cards = listView.current === "cards"}
		<StringCard
			{entry}
			layout={cards ? "card" : "row"}
			rounded={cards}
			border={cards}
			background={cards}
		/>
	{/snippet}
</PagedList>
