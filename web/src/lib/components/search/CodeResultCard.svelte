<script lang="ts">
	import { resolve } from "$app/paths";
	import BookMarked from "$icon/book-marked";
	import GitBranch from "$icon/git-branch";
	import Star from "$icon/star";
	import type { FileResult } from "#lib/api/lexicons/types/org/tangled/temp/search/searchCode.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { formatCount } from "#lib/format.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import Tag from "#lib/components/ui/Tag.svelte";
	import FileMatch from "#lib/components/search/FileMatch.svelte";

	interface Props {
		result: FileResult;
	}

	let { result }: Props = $props();

	const owner = $derived(profileIdentifier(result.repo.owner.handle, result.repo.owner.did));
	const repoHref = $derived(resolve(`/${owner}/${result.repo.slug}` as "/"));
	const branches = $derived([...new Set(result.branches ?? [])]);
</script>

<Card
	padding="none"
	border={false}
	class="flex flex-col gap-xs p-sm text-foreground-default edge-ring-inset"
>
	<!-- the repo row opens the repo; the code below keeps its own file and line links -->
	<div
		class={clickableRow({ class: "flex items-center gap-2xs rounded-sm px-2xs py-3xs" })}
		{@attach rowLink}
	>
		<div class="flex min-w-0 items-center gap-1.5 font-medium">
			<BookMarked class="size-3.5 shrink-0 text-foreground-subtle" aria-hidden="true" />
			<RowLink href={repoHref} class="min-w-0 truncate">{owner}/{result.repo.slug}</RowLink>
		</div>
		<div class="flex min-w-0 flex-wrap gap-2xs">
			{#each branches as branch (branch)}
				<Tag
					color="inset"
					icon={GitBranch}
					title={branch}
					truncate
					class="mr-sm max-w-48 typography-monospace-small font-normal">{branch}</Tag
				>
			{/each}
		</div>
		{#if result.repo.starCount !== undefined}
			<div
				class="order-last ml-auto flex shrink-0 items-center gap-2xs text-foreground-muted"
			>
				<Star class="size-3.5" aria-hidden="true" />
				<span>{formatCount(result.repo.starCount)}</span>
			</div>
		{/if}
	</div>

	<FileMatch {result} />
</Card>
