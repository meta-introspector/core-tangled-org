<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import TagIcon from "$icon/tag";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { TagSummary } from "#lib/components/repo/types.ts";
	import { cn } from "tailwind-variants";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tag: TagSummary;
		// false on the tag's own page, where the card would only link to itself
		link?: boolean;
		children?: Snippet;
	}

	let { ownerHandle, repoName, tag, link = true, children }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const tagHref = $derived(resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/"));
	const shortHash = $derived(tag.commitHash.slice(0, 8));
	const title = $derived(tag.message?.split("\n\n", 1)[0]);
	const body = $derived(tag.message?.split("\n\n").slice(1).join("\n\n").trim());
</script>

<div
	data-testid="tagCard"
	data-name={tag.name}
	class={cn("flex flex-col md:grid md:grid-cols-[13rem_minmax(0,1fr)]", link && clickableRow())}
	{@attach link && rowLink}
>
	<div
		class="flex flex-wrap items-center gap-x-sm gap-y-2xs border-b border-border-default p-md md:flex-col md:flex-nowrap md:items-start md:border-r md:border-b-0"
	>
		{#snippet name()}
			<TagIcon class="size-3.5 shrink-0" aria-hidden="true" />
			<span class="truncate">{tag.name}</span>
		{/snippet}
		{#if link}
			<RowLink
				href={tagHref}
				class="flex min-w-0 items-center gap-xs typography-paragraph-regular font-semibold"
			>
				{@render name()}
			</RowLink>
		{:else}
			<span
				class="flex min-w-0 items-center gap-xs typography-paragraph-regular font-semibold text-foreground-default"
			>
				{@render name()}
			</span>
		{/if}
		<span class="flex items-center gap-xs typography-monospace-small text-foreground-muted">
			<GitCommitHorizontal class="size-3.5 shrink-0" aria-hidden="true" />
			{shortHash}
		</span>
		{#if tag.taggerName}
			<span class="typography-paragraph-small text-foreground-muted">{tag.taggerName}</span>
		{/if}
		{#if tag.when}
			<TimeAgo value={tag.when} class="typography-paragraph-small text-foreground-muted" />
		{/if}
	</div>

	<div class="flex min-w-0 flex-col gap-md p-md">
		{#if title}
			<div class="flex flex-col gap-xs">
				<p data-testid="tagMessageTitle" class="typography-paragraph-large font-semibold">
					{title}
				</p>
				{#if body}
					<p
						class="typography-paragraph-regular whitespace-pre-wrap text-foreground-muted"
					>
						{body}
					</p>
				{/if}
			</div>
		{:else}
			<EmptyState size="inline" message="No message" class="italic" />
		{/if}
		{@render children?.()}
	</div>
</div>
