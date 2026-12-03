<script lang="ts" generics="E extends { uri: string }">
	import type { Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import { prefersReducedMotion } from "svelte/motion";
	import { fade, type TransitionConfig } from "svelte/transition";
	import ChevronDown from "$icon/chevron-down";
	import Button from "#lib/components/ui/Button.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import TimelineCard from "#lib/components/timeline/TimelineCard.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import { formatCount, pluralize } from "#lib/format.ts";
	import {
		CROSSFADE_DURATION,
		CROSSFADE_EASING,
		EXIT_DURATION,
		crossfadeEasing
	} from "#lib/motion/spring.ts";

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
	let footerInView = $state(true);
	let card = $state<HTMLElement>();

	const collapsible = $derived(items.length >= COLLAPSED_COUNT + MIN_HIDDEN);
	const head = $derived(collapsible ? items.slice(0, COLLAPSED_COUNT) : items);
	const rest = $derived(collapsible ? items.slice(COLLAPSED_COUNT) : []);
	const total = $derived(pluralize(items.length, singular, plural));
	const floating = $derived(expanded && !footerInView);

	const toggle = () => {
		expanded = !expanded;
		if (expanded || !card) return;
		const top = card.getBoundingClientRect().top;
		if (top >= 0) return;
		const smooth = !prefersReducedMotion.current && -top < window.innerHeight;
		card.scrollIntoView({ block: "start", behavior: smooth ? "smooth" : "instant" });
	};

	const reveal = (node: Element): TransitionConfig => {
		if (prefersReducedMotion.current) return fade(node, { duration: CROSSFADE_DURATION });
		const height = node.scrollHeight;
		return {
			duration: CROSSFADE_DURATION,
			easing: crossfadeEasing,
			css: (t) => `overflow: clip; height: ${t * height}px; min-height: 0; opacity: ${t}`
		};
	};

	const pop = (node: Element, { duration }: { duration: number }): TransitionConfig =>
		prefersReducedMotion.current
			? fade(node, { duration })
			: {
					duration,
					easing: crossfadeEasing,
					css: (t) => `opacity: ${t}; scale: ${0.95 + 0.05 * t}`
				};

	const watchFooter: Attachment<HTMLElement> = (node) => {
		const observer = new IntersectionObserver(([entry]) => {
			footerInView = entry.isIntersecting;
		});
		observer.observe(node);
		return () => observer.disconnect();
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

{#snippet rows(list: TimelineEvent<E>[])}
	{#each list as item (item.event.uri)}
		<div class="p-sm">
			{@render row(item.event)}
		</div>
	{/each}
{/snippet}

{#snippet toggleButton(floating: boolean)}
	<Button
		variant="ghost"
		size={floating ? "small" : "regular"}
		icon={ChevronDown}
		iconSide={floating ? "left" : "right"}
		aria-expanded={expanded}
		class="pointer-events-auto aria-expanded:bg-transparent aria-expanded:hover:bg-background-inset [&_svg]:transition-[rotate] [&_svg]:duration-(--swap-duration) [&_svg]:ease-(--swap-easing) aria-expanded:[&_svg]:rotate-180 motion-reduce:[&_svg]:transition-none"
		onclick={toggle}
	>
		{expanded ? "Show less" : "Show all"}
	</Button>
{/snippet}

<div
	bind:this={card}
	class="scroll-mt-sm"
	style="--swap-duration: {CROSSFADE_DURATION}ms; --swap-easing: {CROSSFADE_EASING}"
>
	<TimelineCard padded={false}>
		{#snippet header()}
			{@render title()}
			{#if trailing}
				<span class="contents" {@attach hideWhenWrapping}>{@render trailing()}</span>
			{/if}
			<TimeAgo value={items[0].eventAt} class="text-foreground-subtle" />
		{/snippet}

		<div class="divide-y divide-border-default">
			{@render rows(head)}
		</div>

		{#if expanded}
			<div
				class="divide-y divide-border-default border-t border-border-default"
				transition:reveal
			>
				{@render rows(rest)}
			</div>
		{/if}

		{#if collapsible}
			<div class="pointer-events-none sticky bottom-0 z-10 h-0">
				{#if floating}
					<div
						class="absolute inset-x-0 bottom-0 flex h-16 origin-bottom items-end justify-center bg-linear-to-b from-transparent to-background-default pb-sm"
						in:pop={{ duration: CROSSFADE_DURATION }}
						out:pop={{ duration: EXIT_DURATION }}
					>
						{@render toggleButton(true)}
					</div>
				{/if}
			</div>

			<div
				class="flex items-center justify-between border-t border-border-default px-sm py-xs typography-paragraph-small text-foreground-muted"
				{@attach watchFooter}
			>
				<span>
					{#if expanded}
						Showing all {total}
					{:else}
						Showing {formatCount(head.length)} of {total}
					{/if}
				</span>
				{@render toggleButton(false)}
			</div>
		{/if}
	</TimelineCard>
</div>
