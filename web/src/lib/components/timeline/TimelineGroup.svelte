<script lang="ts" generics="E extends { uri: string }">
	import type { Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import ChevronDown from "$icon/chevron-down";
	import ChevronUp from "$icon/chevron-up";
	import Button from "#lib/components/ui/Button.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import TimelineCard from "#lib/components/timeline/TimelineCard.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import { formatCount, pluralize } from "#lib/format.ts";

	const COLLAPSED_COUNT = 3;
	const MIN_HIDDEN = 2;

	let {
		title,
		items,
		singular,
		plural,
		row,
		trailing
	}: {
		title: Snippet;
		items: TimelineEvent<E>[];
		singular: string;
		plural: string;
		row: Snippet<[E]>;
		trailing?: Snippet;
	} = $props();

	let expanded = $state(false);
	let card = $state<HTMLElement>();

	const collapsible = $derived(items.length >= COLLAPSED_COUNT + MIN_HIDDEN);
	const visible = $derived(collapsible && !expanded ? items.slice(0, COLLAPSED_COUNT) : items);
	const total = $derived(pluralize(items.length, singular, plural));

	const toggle = () => {
		expanded = !expanded;
		if (!expanded && card && card.getBoundingClientRect().top < 0) {
			card.scrollIntoView({ block: "start" });
		}
	};

	const hideWhenWrapping: Attachment<HTMLElement> = (node) => {
		const header = node.parentElement!;
		const fit = () => {
			node.style.display = "none";
			const bare = header.offsetHeight;
			node.style.display = "";
			if (header.offsetHeight > bare) node.style.display = "none";
		};
		const observer = new ResizeObserver(fit);
		observer.observe(header);
		return () => observer.disconnect();
	};
</script>

<div bind:this={card} class="scroll-mt-sm">
	<TimelineCard padded={false}>
		{#snippet header()}
			{@render title()}
			{#if trailing}
				<span class="contents" {@attach hideWhenWrapping}>{@render trailing()}</span>
			{/if}
			<TimeAgo value={items[0].eventAt} class="text-foreground-subtle" />
		{/snippet}

		<div class="divide-y divide-border-default">
			{#each visible as item (item.event.uri)}
				<div class="p-sm">
					{@render row(item.event)}
				</div>
			{/each}
		</div>

		{#if collapsible}
			<div
				class="flex items-center justify-between border-t border-border-default px-sm py-xs typography-paragraph-small text-foreground-muted"
			>
				<span>
					{#if expanded}
						Showing all {total}
					{:else}
						Showing {formatCount(visible.length)} of {total}
					{/if}
				</span>
				<Button
					variant="ghost"
					icon={expanded ? ChevronUp : ChevronDown}
					iconSide="right"
					aria-expanded={expanded}
					class="aria-expanded:bg-transparent aria-expanded:hover:bg-background-inset"
					onclick={toggle}
				>
					{expanded ? "Show less" : "Show all"}
				</Button>
			</div>
		{/if}
	</TimelineCard>
</div>
