<script lang="ts">
	import { resolve } from "$app/paths";
	import BookMarked from "$icon/book-marked";
	import Star from "$icon/star";
	import type { FileResult } from "$lib/api/lexicons/types/org/tangled/temp/search/searchCode";
	import { formatCount } from "$lib/format";
	import FileMatch from "./FileMatch.svelte";

	let { result }: { result: FileResult } = $props();

	const repoHref = $derived(resolve(`/${result.repo.owner.handle}/${result.repo.slug}` as "/"));
	const branches = $derived(result.branches ?? []);
</script>

<div
	class="flex flex-col gap-2 rounded-sm border border-border-default bg-background-default p-3 text-foreground-default"
>
	<div class="flex items-center gap-1 px-1">
		<div class="flex min-w-0 items-center gap-1.5 font-medium">
			<BookMarked class="size-4 shrink-0 text-foreground-subtle" aria-hidden="true" />
			<!-- prettier-ignore -->
			<a href={repoHref} class="min-w-0 truncate text-foreground-default no-underline hover:underline"
				>{result.repo.owner.handle}/{result.repo.slug}</a
			>
		</div>
		<div class="flex gap-1">
			{#each branches as branch (branch)}
				<span
					class="shrink-0 rounded-sm bg-background-canvas px-2 py-1 text-xs text-foreground-muted"
					>{branch}</span
				>
			{/each}
		</div>
		{#if result.repo.starCount !== undefined}
			<div class="order-last ml-auto flex shrink-0 items-center gap-1 text-foreground-muted">
				<Star class="size-4" aria-hidden="true" />
				<span>{formatCount(result.repo.starCount)}</span>
			</div>
		{/if}
	</div>

	<FileMatch {result} />
</div>
