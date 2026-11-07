<script lang="ts">
	import { dev } from "$app/env";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import BookBookmark from "$icon/book-bookmark";
	import BookMarked from "$icon/book-marked";
	import { getPinnedEdit } from "#lib/components/profile/pinnedEdit.svelte.ts";
	import PinnedRepositories from "#lib/components/profile/PinnedRepositories.svelte";
	import type { RepoCardData } from "#lib/components/profile/types.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";

	interface Props {
		pinned: RepoCardData[];
		actor: string;
		repos: number;
	}

	let { pinned, actor, repos }: Props = $props();

	const edit = getPinnedEdit();

	const repositoriesHref = $derived(
		`/${actor}?${new URLSearchParams({
			tab: "repos",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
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
				href={repositoriesHref}
				action={newRepository}
			/>
		{/if}
	</div>
</div>
