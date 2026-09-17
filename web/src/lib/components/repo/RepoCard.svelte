<script lang="ts">
	import { resolve } from "$app/paths";
	import type { Snippet } from "svelte";
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import RepoCardContent from "$lib/components/repo/RepoCardContent.svelte";
	import type { RepoCardData, StarChange } from "$lib/components/profile/types";
	import { navigatingTo } from "$lib/navPulse";
	let {
		repo,
		starButton = true,
		showOwner = true,
		border = true,
		shadow = false,
		background = true,
		padding = "regular",
		onStar,
		action
	}: {
		repo: RepoCardData;
		onStar?: (change: StarChange) => void;
		starButton?: boolean;
		showOwner?: boolean;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
		padding?: CardVariants["padding"];
		action?: Snippet;
	} = $props();

	const href = $derived(resolve(`/${repo.ownerHandle}/${repo.name}` as "/"));
</script>

{#snippet body()}
	<RepoCardContent {repo} {starButton} {showOwner} {onStar} />
{/snippet}

<Card
	{border}
	{shadow}
	{background}
	{padding}
	class={navigatingTo(href) ? "row-breathe" : undefined}
>
	{#if action}
		<div class="flex items-center gap-3">
			<div class="min-w-0 flex-1">
				{@render body()}
			</div>
			{@render action()}
		</div>
	{:else}
		{@render body()}
	{/if}
</Card>
