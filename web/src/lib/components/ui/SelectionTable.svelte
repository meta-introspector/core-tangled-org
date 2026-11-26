<script lang="ts" generics="T">
	import type { Snippet } from "svelte";
	import { tick } from "svelte";
	import Search from "$icon/search";
	import X from "$icon/x";
	import Button from "#lib/components/ui/Button.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import Pagination from "#lib/components/ui/Pagination.svelte";

	interface Props {
		items: readonly T[];
		selected?: string[];
		key: (item: T) => string;
		label: (item: T) => string;
		grid: string;
		noun: string;
		searchSpan?: string;
		empty?: string;
		disabled?: boolean;
		selectable?: boolean;
		search?: (items: readonly T[], query: string) => readonly T[];
		locked?: (item: T) => boolean;
		editing?: (item: T) => boolean;
		header: Snippet;
		row: Snippet<[T]>;
	}

	let {
		items,
		selected = $bindable([]),
		key,
		label,
		grid,
		noun,
		searchSpan = "",
		empty = `No ${noun} found.`,
		disabled = false,
		selectable = true,
		search,
		locked = () => false,
		editing = () => false,
		header,
		row
	}: Props = $props();

	const PAGE_SIZE = 10;

	let page = $state(1);
	let searching = $state(false);
	let query = $state("");
	let searchInput = $state<HTMLInputElement>();
	let searchButton = $state<HTMLAnchorElement | HTMLButtonElement>();
	let lastTouched = $state<string>();

	const filtered = $derived.by(() => {
		const q = query.trim().toLowerCase();
		if (!q) return items;
		return search
			? search(items, q)
			: items.filter((item) => label(item).toLowerCase().includes(q));
	});
	const pageCount = $derived(Math.ceil(filtered.length / PAGE_SIZE));
	const visible = $derived(filtered.slice((page - 1) * PAGE_SIZE, page * PAGE_SIZE));

	$effect(() => {
		if (page > Math.max(pageCount, 1)) page = Math.max(pageCount, 1);
	});

	const chosen = $derived(new Set(selected));
	const selectedCount = $derived(items.filter((item) => chosen.has(key(item))).length);
	const filteredSelectedCount = $derived(filtered.filter((item) => chosen.has(key(item))).length);
	const allSelected = $derived(filtered.length > 0 && filteredSelectedCount === filtered.length);

	const toggle = (item: T) => {
		const id = key(item);
		lastTouched = id;
		selected = chosen.has(id) ? selected.filter((other) => other !== id) : [...selected, id];
	};

	const toggleAll = () => {
		const ids = new Set(filtered.map(key));
		selected = allSelected
			? selected.filter((id) => !ids.has(id))
			: [...selected, ...filtered.map(key).filter((id) => !chosen.has(id))];
	};

	const pageOf = (id: string | undefined) => {
		const index = id === undefined ? -1 : items.findIndex((item) => key(item) === id);
		return index < 0 ? 1 : Math.floor(index / PAGE_SIZE) + 1;
	};

	const onQuery = (next: string) => {
		const cleared = query.trim() !== "" && next.trim() === "";
		query = next;
		page = cleared ? pageOf(lastTouched) : 1;
	};

	const openSearch = async () => {
		searching = true;
		await tick();
		searchInput?.focus();
	};

	const closeSearch = () => {
		searching = false;
		onQuery("");
	};

	const dismissSearch = async () => {
		closeSearch();
		await tick();
		searchButton?.focus();
	};

	const onRowClick = (event: MouseEvent, item: T) => {
		if (!selectable || disabled || locked(item) || editing(item)) return;
		if ((event.target as Element).closest("button, label, input, a")) return;
		toggle(item);
	};
</script>

<LayerCard>
	{#if items.length}
		<div
			class="{grid} min-h-10 items-center gap-x-3 px-3 py-1 typography-paragraph-regular text-foreground-muted"
		>
			{#if selectable}
				<Checkbox
					class="hit-area-x-3 hit-area-y-1.5"
					checked={allSelected}
					indeterminate={filteredSelectedCount > 0 && !allSelected}
					{disabled}
					onchange={toggleAll}
					aria-label={allSelected ? `Deselect all ${noun}` : `Select all ${noun}`}
				/>
			{/if}
			{#if searching}
				<Input
					bind:element={searchInput}
					class="-mr-2xs {searchSpan}"
					iconLeft={Search}
					value={query}
					placeholder="Search {noun}"
					aria-label="Search {noun}"
					oninput={(event) => onQuery(event.currentTarget.value)}
					onkeydown={(event) => {
						if (event.key === "Escape") void dismissSearch();
					}}
					onblur={() => {
						if (!query.trim()) closeSearch();
					}}
				/>
				<Button
					variant="ghost"
					square
					icon={X}
					aria-label="Clear search"
					onclick={dismissSearch}
				/>
			{:else}
				{#if selectable && selectedCount > 0}
					<span class="tabular-nums {searchSpan}"
						>{selectedCount}/{items.length} selected</span
					>
				{:else}
					{@render header()}
				{/if}
				<Button
					variant="ghost"
					square
					icon={Search}
					aria-label="Search {noun}"
					bind:ref={searchButton}
					{disabled}
					onclick={openSearch}
				/>
			{/if}
		</div>
	{/if}
	<LayerCardPrimary padding="none">
		{#each visible as item (key(item))}
			{@const off = disabled || locked(item)}
			<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
			<div
				class="{grid} min-h-11 items-center gap-x-3 gap-y-xs border-b border-border-default px-3 py-1.5 typography-paragraph-regular last:border-b-0 {editing(
					item
				) || !selectable
					? ''
					: off
						? 'cursor-not-allowed text-foreground-disabled'
						: 'cursor-pointer hover:bg-background-subtle'}"
				onclick={(event) => onRowClick(event, item)}
			>
				{#if selectable}
					<Checkbox
						class="hit-area-3"
						checked={chosen.has(key(item))}
						disabled={off}
						onchange={() => toggle(item)}
						aria-label={`Select ${label(item)}`}
					/>
				{/if}
				{@render row(item)}
			</div>
		{:else}
			<p class="p-sm typography-paragraph-small text-foreground-muted">
				{query.trim() ? `No ${noun} match your search.` : empty}
			</p>
		{/each}
	</LayerCardPrimary>
	{#if pageCount > 1}
		<div class="flex justify-center py-1">
			<Pagination bind:page total={pageCount} {disabled} />
		</div>
	{/if}
</LayerCard>
