<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
	import FollowCard from "#lib/components/profile/FollowCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import {
		createOffsetPager,
		discoveredPageCount,
		pageCount
	} from "#lib/components/profile/pagination.svelte.ts";
	import { PROFILE_PAGE_LIMIT } from "#lib/components/profile/pages.ts";
	import profileFollowcardBordered from "#lib/bones/profile-followcard--bordered.bones.json";
	import type { PersonData } from "#lib/components/profile/types.ts";

	interface Props {
		initialPage: number;
		initial: PersonData[];
		total?: number;
		title: string;
		emptyMessage: string;
		fetchPage: (ctx: BobbinContext, offset: number) => Promise<PersonData[]>;
	}

	let { initialPage, initial, total, title, emptyMessage, fetchPage }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial })),
		PROFILE_PAGE_LIMIT,
		(offset) => fetchPage(createBobbinClient({ serviceUrl: auth.bobbinUrl }), offset)
	);
	const pages = $derived(
		total !== undefined
			? pageCount(total, PROFILE_PAGE_LIMIT)
			: discoveredPageCount(pager.state.page, pager.hasNext)
	);
</script>

<PagedList
	{pager}
	{pages}
	{total}
	{title}
	{emptyMessage}
	rowCapture={profileFollowcardBordered}
	key={(person) => person.did}
>
	{#snippet row(person)}
		<FollowCard {person} border={true} />
	{/snippet}
</PagedList>
