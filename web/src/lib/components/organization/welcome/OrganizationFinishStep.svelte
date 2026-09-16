<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const finishTile = tv({
		slots: {
			root: "flex flex-col gap-2 rounded-sm border border-border-default p-4",
			heading: "flex items-center gap-2 typography-paragraph-regular text-foreground-default",
			body: "flex-1 typography-paragraph-small text-foreground-muted",
			action: "ml-auto flex w-fit items-center gap-1 typography-paragraph-small text-foreground-default no-underline hover:underline"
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
	import BookPlus from "$icon/book-plus";
	import Building2 from "$icon/building-2";
	import UsersRound from "$icon/users-round";
	import StepHeader from "$lib/components/welcome/StepHeader.svelte";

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

	const tiles = $derived<
		{
			icon: Component<SvelteHTMLElements["svg"]>;
			title: string;
			body: string;
			href: string;
			action: string;
		}[]
	>([
		{
			icon: Building2,
			title: "View the organization",
			body: "See how the profile looks to everyone else.",
			href: `/${handle}`,
			action: "Open"
		},
		{
			icon: UsersRound,
			title: "Invite members",
			body: "Bring in the people who work here.",
			href: `/${handle}/settings/members/new`,
			action: "Invite"
		},
		{
			icon: BookPlus,
			title: "Create a repository",
			body: "Start something new under this organization.",
			href: "/repo/new",
			action: "Create"
		}
	]);
</script>

<div class="flex flex-col gap-6">
	<StepHeader title="The organization is ready" subtitle="Here are a few things to do next:" />

	<div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
		{#each tiles as item, index (item.title)}
			{@const Icon = item.icon}
			<div class={slot.root()} in:fly={tileTransition(index)}>
				<span class={slot.heading()}>
					<Icon class="size-4 shrink-0" aria-hidden="true" />
					{item.title}
				</span>
				<p class={slot.body()}>{item.body}</p>
				<a href={resolve(item.href as "/")} class={slot.action()}>
					{item.action}
					<ArrowRight class="size-4 shrink-0" aria-hidden="true" />
				</a>
			</div>
		{/each}
	</div>
</div>
