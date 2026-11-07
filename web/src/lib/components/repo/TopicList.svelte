<script lang="ts">
	import { untrack } from "svelte";
	import { resolve } from "$app/paths";
	import { button } from "#lib/components/ui/Button.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";

	interface Props {
		topics: string[];
	}

	let { topics }: Props = $props();

	const GAP = 4;

	let containerWidth = $state(0);
	let tagRefs: (HTMLElement | undefined)[] = $state([]);
	let moreRef: HTMLElement | undefined = $state();
	let expanded = $state(false);
	let visibleCount = $state(untrack(() => topics.length));

	$effect(() => {
		if (topics.length === 0) {
			visibleCount = 0;
			return;
		}

		const lastTag = tagRefs[topics.length - 1];
		if (!lastTag) return;

		if (lastTag.offsetLeft + lastTag.offsetWidth <= containerWidth) {
			visibleCount = topics.length;
			return;
		}

		const moreWidth = moreRef?.offsetWidth ?? 0;
		let fit = 0;
		for (const el of tagRefs) {
			if (!el) break;
			const rightEdge = el.offsetLeft + el.offsetWidth;
			if (rightEdge + GAP + moreWidth > containerWidth) break;
			fit++;
		}
		visibleCount = Math.max(1, fit);
	});

	const hiddenCount = $derived(topics.length - visibleCount);

	const searchHref = (topic: string) =>
		resolve(`/search?${new URLSearchParams({ q: topic })}` as "/search");

	const more = button({ variant: "ghost", size: "small", class: "-my-1" });
</script>

{#snippet chip(topic: string)}
	<Tag
		href={searchHref(topic)}
		title={topic}
		data-testid="topicChip"
		data-topic={topic}
		color="muted"
		truncate>{topic}</Tag
	>
{/snippet}

{#if topics.length}
	<div class="relative min-w-0" bind:clientWidth={containerWidth}>
		<div
			class="pointer-events-none invisible absolute inset-x-0 top-0 flex items-center gap-2xs overflow-hidden"
			aria-hidden="true"
		>
			{#each topics as topic, i (topic)}
				<span bind:this={tagRefs[i]} class="inline-flex shrink-0"
					><Tag color="muted">{topic}</Tag></span
				>
			{/each}
			<span bind:this={moreRef} class="inline-flex shrink-0"
				><span class={more}>+{topics.length} more</span></span
			>
		</div>

		<div class="flex flex-wrap items-center gap-2xs">
			{#each topics.slice(0, visibleCount) as topic (topic)}
				{@render chip(topic)}
			{/each}
			{#if hiddenCount > 0}
				<details bind:open={expanded} class="contents">
					<summary class={more}>+{hiddenCount} more</summary>
					<div class="flex basis-full flex-wrap items-center gap-2xs">
						{#each topics.slice(visibleCount) as topic (topic)}
							{@render chip(topic)}
						{/each}
					</div>
				</details>
			{/if}
		</div>
	</div>
{/if}

<style>
	summary {
		list-style: none;
	}
	summary::-webkit-details-marker {
		display: none;
	}
	summary::marker {
		display: none;
	}
</style>
