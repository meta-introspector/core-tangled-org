<script lang="ts">
	import { dev } from "$app/env";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import ArrowRight from "$icon/arrow-right";
	import BookBookmark from "$icon/book-bookmark";
	import BookMarked from "$icon/book-marked";
	import { getPinnedEdit } from "#lib/components/profile/pinnedEdit.svelte.ts";
	import AvatarList, { MAX } from "#lib/components/profile/AvatarList.svelte";
	import PinnedRepositories from "#lib/components/profile/PinnedRepositories.svelte";
	import type { PersonData, RepoCardData } from "#lib/components/profile/types.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";

	interface Props {
		pinned: RepoCardData[];
		members: PersonData[];
		actor: string;
		repos: number;
	}

	let { pinned, members, actor, repos }: Props = $props();

	const edit = getPinnedEdit();

	const tabHref = (tab: string) =>
		`/${actor}?${new URLSearchParams({
			tab,
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`;
</script>

{#snippet newRepository()}
	{#if edit?.canPin}
		<Button
			variant="primary"
			size="small"
			icon={BookBookmark}
			href={resolve(`/repo/new?${new URLSearchParams({ owner: edit.handle })}` as "/")}
			>New repository</Button
		>
	{/if}
{/snippet}

<div class="grid grid-cols-1 gap-x-md gap-y-xl p-md md:grid-cols-2">
	<!-- TODO: language logic -->

	{#if members.length > 0}
		<section class="@container space-y-xs md:col-span-2">
			<div class="flex items-center justify-between gap-xs">
				<h2 class="px-xs typography-paragraph-regular font-medium">Members</h2>
				<Button
					variant="ghost"
					href={resolve(tabHref("members") as "/")}
					icon={ArrowRight}
					iconSide="right"
				>
					View all members
				</Button>
			</div>
			<div class="px-xs">
				<AvatarList people={members.slice(0, MAX)} size="regular" />
			</div>
		</section>
	{/if}

	<div class="md:col-span-2">
		{#if repos === 0}
			<EmptyState
				icon={BookMarked}
				message="No repositories yet."
				messageDirection="vertical"
				border={false}
				background={false}
			>
				{@render newRepository()}
			</EmptyState>
		{:else}
			<PinnedRepositories
				repositories={pinned}
				{actor}
				href={tabHref("repos")}
				action={newRepository}
			/>
		{/if}
	</div>
</div>
