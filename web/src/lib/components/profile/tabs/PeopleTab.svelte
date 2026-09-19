<script lang="ts">
	import { untrack } from "svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import FollowCard from "$lib/components/profile/FollowCard.svelte";
	import PagedList from "$lib/components/profile/PagedList.svelte";
	import { createOffsetPager, pageCount } from "$lib/components/profile/pagination.svelte";
	import { PROFILE_PAGE_LIMIT, fetchPeoplePage } from "$lib/components/profile/pages";
	import profileFollowcardBordered from "$lib/bones/profile-followcard--bordered.bones.json";
	import type { PersonData } from "$lib/components/profile/types";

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
	listClass="flex flex-col gap-sm"
	key={(person) => person.did}
>
	{#snippet row(person)}
		<FollowCard {person} border={true} />
	{/snippet}
</PagedList>
