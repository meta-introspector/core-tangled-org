<script lang="ts">
	import { untrack } from "svelte";
	import Users from "$icon/users";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import FollowCard from "#lib/components/profile/FollowCard.svelte";
	import PagedList from "#lib/components/profile/PagedList.svelte";
	import { createOffsetPager, pageCount } from "#lib/components/profile/pagination.svelte.ts";
	import { PROFILE_PAGE_LIMIT, fetchPeoplePage } from "#lib/components/profile/pages.ts";
	import profileFollowcardBordered from "#lib/bones/profile-followcard--bordered.bones.json";
	import type { PersonData } from "#lib/components/profile/types.ts";

	interface Props {
		initialPage: number;
		initial: PersonData[];
		total: number;
		did: string;
		direction: "followers" | "following";
		title: string;
		emptyMessage: string;
	}

	let { initialPage, initial, total, did, direction, title, emptyMessage }: Props = $props();

	const auth = getAuth();

	const pager = createOffsetPager(
		untrack(() => ({ page: initialPage, items: initial })),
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
	icon={Users}
	{emptyMessage}
	rowCapture={profileFollowcardBordered}
	key={(person) => person.did}
>
	{#snippet row(person)}
		<FollowCard {person} rounded={false} background />
	{/snippet}
</PagedList>
