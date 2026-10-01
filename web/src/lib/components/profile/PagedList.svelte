<script module lang="ts">
	/** the tab skeletons use this too so nothing shifts when the real list loads */
	export const pagedListClass = "grid gap-sm md:grid-cols-2";
</script>

<script lang="ts" generics="T">
	import type { Snippet } from "svelte";
	import Bones, { type BonesCapture } from "$lib/components/ui/Bones.svelte";
	import Error from "$lib/components/ui/Error.svelte";
	import Pagination from "$lib/components/ui/Pagination.svelte";
	import Section from "$lib/components/ui/Section.svelte";
	import { pageRows, type OffsetPager } from "$lib/components/profile/pagination.svelte";

	interface Props {
		pager: OffsetPager<T>;
		pages: number;
		/** single-row skeleton, repeated to fill the loading page */
		rowCapture: BonesCapture;
		/** total items if known, so the last page's skeleton doesn't overshoot */
		total?: number;
		title?: string;
		emptyMessage: string;
		listClass?: string;
		key: (item: T) => string;
		row: Snippet<[T]>;
		header?: Snippet;
	}

	let {
		pager,
		pages,
		rowCapture,
		total,
		title,
		emptyMessage,
		listClass = pagedListClass,
		key,
		row,
		header
	}: Props = $props();

	const loading = $derived(pager.state.kind === "loading");
</script>

<Section {title} empty={!loading && pager.items.length === 0} {emptyMessage} {listClass} {header}>
	{#if loading}
		<!-- the rows sit in the section's own grid, a second grid here would make them one cell -->
		<Bones
			capture={rowCapture}
			class="contents"
			repeat={pageRows(pager.state.page, pager.limit, total)}
		/>
	{:else}
		{#each pager.items as item (key(item))}
			{@render row(item)}
		{/each}
	{/if}
	{#snippet footer()}
		{#if pages > 1}
			<div class="mt-md flex justify-center">
				<Pagination
					page={pager.state.page}
					total={pages}
					labels
					disabled={loading}
					onchange={pager.select}
					class="gap-lg"
				/>
			</div>
		{/if}
		{#if pager.state.kind === "failed"}
			<Error label="couldn't load that page. try again." class="mt-xs" />
		{/if}
	{/snippet}
</Section>
