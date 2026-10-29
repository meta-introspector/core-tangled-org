<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import TagIcon from "$icon/tag";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { TagSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tag: TagSummary;
		children?: Snippet;
	}

	let { ownerHandle, repoName, tag, children }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const tagHref = $derived(resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/"));
	const commitHref = $derived(resolve(`${base}/commit/${tag.commitHash}` as "/"));
	const shortHash = $derived(tag.commitHash.slice(0, 8));
	const title = $derived(tag.message?.split("\n\n", 1)[0]);
	const body = $derived(tag.message?.split("\n\n").slice(1).join("\n\n").trim());
</script>

<div
	data-testid="tagCard"
	data-name={tag.name}
	class="flex flex-col md:grid md:grid-cols-[13rem_minmax(0,1fr)]"
>
	<div
		class="flex flex-wrap items-center gap-x-sm gap-y-2xs border-b border-border-default p-md md:flex-col md:flex-nowrap md:items-start md:border-r md:border-b-0"
	>
		<a
			href={tagHref}
			class="flex min-w-0 items-center gap-xs typography-paragraph-regular font-semibold text-foreground-default no-underline hover:underline"
		>
			<TagIcon class="size-3.5 shrink-0" aria-hidden="true" />
			<span class="truncate">{tag.name}</span>
		</a>
		<a
			href={commitHref}
			class="flex items-center gap-xs typography-monospace-small text-foreground-muted no-underline hover:underline"
		>
			<GitCommitHorizontal class="size-3.5 shrink-0" aria-hidden="true" />
			{shortHash}
		</a>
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
