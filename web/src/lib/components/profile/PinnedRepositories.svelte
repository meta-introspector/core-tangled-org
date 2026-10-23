<script lang="ts">
	import { untrack } from "svelte";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import { PINNED_LIMIT } from "#lib/api/pinning.ts";
	import { getPinnedEdit } from "#lib/components/profile/pinnedEdit.svelte.ts";
	import PinnedReposEditor from "#lib/components/profile/PinnedReposEditor.svelte";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import { repoKey, type RepoCardData } from "#lib/components/profile/types.ts";

	interface Props {
		repositories: RepoCardData[];
		handle: string;
		href?: string;
		showOwner?: boolean;
	}

	let { repositories, handle, href, showOwner = false }: Props = $props();

	const edit = getPinnedEdit();
	untrack(() => edit?.remember(repositories));
	const shown = $derived(edit ? edit.shown(repositories) : repositories);
</script>

<section class="@container space-y-xs">
	<h2 class="px-xs typography-paragraph-regular font-medium">Pinned repositories</h2>
	{#if edit?.editing}
		<PinnedReposEditor
			bind:keys={edit.keys}
			bind:cards={edit.cards}
			did={edit.did}
			handle={edit.handle}
			{showOwner}
		/>
	{:else if shown.length > 0}
		<div class="grid gap-xs @min-[42rem]:grid-cols-2">
			{#each shown.slice(0, PINNED_LIMIT) as repo (repoKey(repo))}
				<RepoCard {repo} starButton={false} {showOwner} uniformHeight />
			{/each}
		</div>
		<div class="flex justify-end pt-xs">
			<Button
				variant="ghost"
				href={resolve((href ?? `/${handle}?tab=repos`) as "/")}
				icon={ArrowRight}
				iconSide="right"
			>
				View all repositories
			</Button>
		</div>
	{:else}
		<EmptyState message="No pinned repositories." />
	{/if}
</section>
