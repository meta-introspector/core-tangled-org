<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const finishTile = tv({
		slots: {
			root: "flex flex-col gap-xs rounded-md border border-border-default p-md",
			heading:
				"flex items-center gap-xs typography-paragraph-regular text-foreground-default",
			body: "flex-1 typography-paragraph-small text-foreground-muted",
			action: "-mr-2 ml-auto"
		}
	});

	export type FinishTileVariants = VariantProps<typeof finishTile>;

	const TILE_STAGGER_MS = 60;
	const TILE_MAX_DELAY_MS = 140;
</script>

<script lang="ts">
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { quintOut } from "svelte/easing";
	import { prefersReducedMotion } from "svelte/motion";
	import { fly } from "svelte/transition";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Button from "#lib/components/ui/Button.svelte";
	import type { ExternalHref } from "#lib/safeHref.ts";
	import BookPlus from "$icon/book-plus";
	import Layers2 from "$icon/layers-2";
	import Server from "$icon/server";
	import StepHeader from "#lib/components/welcome/StepHeader.svelte";

	let { handle }: { handle: string } = $props();

	const slot = finishTile();

	function tileTransition(index: number) {
		return {
			y: prefersReducedMotion.current ? 0 : 8,
			duration: prefersReducedMotion.current ? 0 : 220,
			delay: prefersReducedMotion.current
				? 0
				: Math.min(index * TILE_STAGGER_MS, TILE_MAX_DELAY_MS),
			easing: quintOut
		};
	}

	const newRepoHref = $derived(
		resolve(`/repo/new?${new URLSearchParams({ owner: handle })}` as "/")
	);

	const docs: {
		icon: Component<SvelteHTMLElements["svg"]>;
		title: string;
		body: string;
		href: ExternalHref;
	}[] = [
		{
			icon: Server,
			title: "Host your own knot",
			body: "Host repositories on your own infrastructure with knots.",
			href: "https://docs.tangled.org/knots/self-hosting/"
		},
		{
			icon: Layers2,
			title: "Host your own spindle",
			body: "Run CI jobs on your own infrastructure using spindles.",
			href: "https://docs.tangled.org/spindles/self-hosting/"
		}
	];
</script>

{#snippet heading(Icon: Component<SvelteHTMLElements["svg"]>, title: string)}
	<span class={slot.heading()}>
		<Icon class="size-4 shrink-0" aria-hidden="true" />
		{title}
	</span>
{/snippet}

<div class="flex flex-col gap-xl">
	<StepHeader title="You are good to go!" subtitle="Here are a few things to do next:" />

	<div class="grid grid-cols-1 gap-sm sm:grid-cols-3">
		<div class={slot.root()} in:fly={tileTransition(0)}>
			{@render heading(BookPlus, "Create a repository")}
			<p class={slot.body()}>Start something new under this organization.</p>
			<Button
				href={newRepoHref}
				variant="ghost"
				size="small"
				icon={ArrowRight}
				iconSide="right"
				class={slot.action()}
			>
				Create
			</Button>
		</div>

		{#each docs as doc, index (doc.title)}
			<div class={slot.root()} in:fly={tileTransition(1 + index)}>
				{@render heading(doc.icon, doc.title)}
				<p class={slot.body()}>{doc.body}</p>
				<Button
					href={doc.href}
					variant="ghost"
					size="small"
					icon={ArrowRight}
					iconSide="right"
					class={slot.action()}
				>
					Read the guide
				</Button>
			</div>
		{/each}
	</div>
</div>
