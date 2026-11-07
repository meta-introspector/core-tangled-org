<script lang="ts">
	import InlineMarkdown from "#lib/components/ui/InlineMarkdown.svelte";
	import { resolve } from "$app/paths";
	import Star from "$icon/star";
	import { formatCount } from "#lib/format.ts";
	import { repoKey, type RepoCardData } from "#lib/components/profile/types.ts";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import {
		LANGUAGE_COLOR_FALLBACK,
		LANGUAGE_COLORS
	} from "#lib/components/repo/languageColors.ts";

	let { repos }: { repos: RepoCardData[] } = $props();
</script>

{#if repos.length > 0}
	<div class="flex flex-col p-2xs">
		{#each repos as repo (repoKey(repo))}
			<div
				class={clickableRow({
					hover: "none",
					class: "flex min-w-0 flex-col gap-2xs rounded-[calc(var(--radius-md)-1px-var(--spacing-2xs))] p-sm hover:bg-background-canvas dark:hover:bg-background-inset"
				})}
				{@attach rowLink}
			>
				<span class="flex items-center justify-between gap-md">
					<RowLink
						href={resolve(`/${repo.ownerHandle}/${repo.name}` as "/")}
						class="block truncate font-medium"
					>
						{repo.ownerHandle}/{repo.name}
					</RowLink>
					<span
						class="flex shrink-0 items-center gap-2xs typography-paragraph-small text-foreground-muted tabular-nums"
					>
						<Star class="size-sm shrink-0" aria-hidden="true" />
						{formatCount(repo.stars ?? 0)}
					</span>
				</span>
				{#if repo.description}
					<span
						class="line-clamp-1 block typography-paragraph-small text-foreground-muted"
					>
						<InlineMarkdown text={repo.description} links={false} />
					</span>
				{/if}
				{#if repo.language}
					<span
						class="flex items-center gap-xs typography-paragraph-small text-foreground-muted"
					>
						<ColorBall
							color={LANGUAGE_COLORS[repo.language] ?? LANGUAGE_COLOR_FALLBACK}
							class="size-2.5"
						/>
						<span class="truncate">{repo.language}</span>
					</span>
				{/if}
			</div>
		{/each}
	</div>
{:else}
	<EmptyState
		size="inline"
		message="No trending repositories this week"
		class="justify-center rounded-b bg-background-canvas p-xl"
	/>
{/if}
