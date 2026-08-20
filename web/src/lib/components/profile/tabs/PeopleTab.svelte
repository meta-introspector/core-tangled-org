<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import FollowCard from "../FollowCard.svelte";
	import PagedList from "../PagedList.svelte";
	import { createOffsetPager, pageCount } from "../pagination.svelte";
	import { PROFILE_PAGE_LIMIT, fetchPeoplePage } from "../pages";
	import profileFollowcardBordered from "$lib/bones/profile-followcard--bordered.bones.json";
	import type { PersonData } from "../types";

	interface Props {
		initial: PersonData[];
		total: number;
		did: string;
		direction: "followers" | "following";
		title: string;
		emptyMessage: string;
	}

	let { initial, total, did, direction, title, emptyMessage }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => initial),
		PROFILE_PAGE_LIMIT,
		(offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			return fetchPeoplePage(ctx, {
				did,
				viewerDid: auth.currentDid ?? undefined,
				direction,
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
	{title}
	{emptyMessage}
	rowCapture={profileFollowcardBordered}
	listClass="flex flex-col gap-8"
	key={(person) => person.did}
>
	{#snippet row(person)}
		<FollowCard {person} border={true} />
	{/snippet}
</PagedList>
