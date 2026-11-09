<script module lang="ts">
	import { cn } from "tailwind-variants";
	import { card } from "#lib/components/ui/Card.svelte";
	import { listRows } from "#lib/components/ui/ListPanel.svelte";

	export const pagedListClass = cn(card({ padding: "none" }), listRows);

	export const switchableListClass = {
		cards: "list-morph grid grid-cols-1 gap-sm md:grid-cols-2",
		list: "list-morph flex flex-col gap-sm"
	};
</script>

<script lang="ts" generics="T">
	import { isSample } from "#lib/components/ui/sample.ts";
	import { untrack, type Component, type Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import Pagination from "#lib/components/ui/Pagination.svelte";
	import Section from "#lib/components/ui/Section.svelte";
	import ListViewSwitch from "#lib/components/profile/ListViewSwitch.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { pageRows, type OffsetPager } from "#lib/components/profile/pagination.svelte.ts";
	import { currentPage, pushPage, replacePage } from "#lib/pagination.svelte.ts";

	interface Props {
		pager: OffsetPager<T>;
		pages: number;
		sample: T;
		/** total items if known, so the last page's skeleton doesn't overshoot */
		total?: number;
		title?: string;
		/** shown before the title; the switchable header has no room for it */
		icon?: Component<SvelteHTMLElements["svg"]>;
		emptyMessage: string;
		listClass?: string;
		switchable?: boolean;
		key: (item: T) => string;
		row: Snippet<[T]>;
		header?: Snippet;
	}

	let {
		pager,
		pages,
		sample,
		total,
		title,
		icon,
		emptyMessage,
		listClass,
		switchable = false,
		key,
		row,
		header
	}: Props = $props();

	const loading = $derived(pager.state.kind === "loading");
	const samples = $derived(
		Array.from({ length: pageRows(pager.state.page, pager.limit, total) }, () => sample)
	);

	const follow = async (target: number): Promise<void> => {
		await pager.select(target);
		const next = currentPage();
		if (next !== target) return follow(next);
	};

	const inSample = isSample();

	$effect(() => {
		if (inSample) return;
		const target = currentPage();
		untrack(() => void follow(target));
	});

	$effect(() => {
		if (inSample) return;
		const { state, items } = pager;
		if (state.kind === "at-page" && items.length === 0 && state.page > pages) {
			const last = pages;
			untrack(() => replacePage(last));
		}
	});

	const select = async (target: number) => {
		const from = currentPage();
		await pager.select(target);
		if (currentPage() !== from) return follow(currentPage());
		if (target !== from && pager.state.kind === "at-page" && pager.state.page === target)
			pushPage(target);
	};
</script>

{#snippet actions()}
	<ListViewSwitch />
{/snippet}

{#snippet iconHeader()}
	{@const Icon = icon!}
	<h2 class="flex items-center gap-xs px-xs pb-md typography-paragraph-large font-medium">
		<Icon class="size-4 shrink-0" aria-hidden="true" />
		{title}
	</h2>
	{@render header?.()}
{/snippet}

<Section
	title={icon && !switchable ? undefined : title}
	empty={!loading && pager.items.length === 0}
	{emptyMessage}
	listClass=""
	actions={switchable ? actions : undefined}
	header={icon && !switchable ? iconHeader : header}
>
	{#key pager.state.page}
		<Skeleton data={loading ? null : pager.items} sample={samples}>
			{#snippet children(items: T[])}
				<div
					class={listClass ??
						(switchable ? switchableListClass[listView.current] : pagedListClass)}
				>
					{#each items as item, index (items === samples ? index : key(item))}
						{@render row(item)}
					{/each}
				</div>
			{/snippet}
		</Skeleton>
	{/key}
	{#snippet footer()}
		{#if pages > 1}
			<div class="mt-md flex justify-center" data-vt="move">
				<Pagination
					page={pager.state.page}
					total={pages}
					labels
					disabled={loading}
					onchange={(target) => void select(target)}
				/>
			</div>
		{/if}
		{#if pager.state.kind === "failed"}
			<Error label="couldn't load that page. try again." class="mt-xs" />
		{/if}
	{/snippet}
</Section>
