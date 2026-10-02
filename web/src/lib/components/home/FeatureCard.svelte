<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const featureCard = tv({
		slots: {
			root: "relative grid h-[calc(100svh-2*var(--spacing-md))] w-full origin-top grid-cols-1 grid-rows-[auto_minmax(0,1fr)] gap-xl overflow-hidden rounded-[calc(var(--radius-xl)+var(--card-pad)+1px)] border p-(--card-pad) text-foreground-default [--card-pad:var(--spacing-lg)] md:h-136 md:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] md:grid-rows-1 md:gap-2xl md:[--card-pad:var(--spacing-2xl)]",
			title: "text-3xl font-bold whitespace-pre-line md:text-4xl",
			body: "typography-paragraph-large text-foreground-muted",
			link: "inline-flex w-fit items-center gap-2xs font-medium text-foreground-default hover:underline",
			badge: "flex size-12 items-center justify-center rounded-xl text-foreground-link-info",
			stage: "relative flex min-h-0 items-center justify-center overflow-hidden rounded-xl p-md"
		},
		variants: {
			tone: {
				paper: {
					root: "border-border-default bg-background-default",
					badge: "bg-background-canvas",
					stage: "bg-background-canvas"
				},
				stone: {
					root: "border-border-default bg-background-inset",
					badge: "bg-background-default",
					stage: "bg-background-subtle dark:bg-background-canvas"
				}
			}
		},
		defaultVariants: { tone: "paper" }
	});

	export type FeatureCardVariants = VariantProps<typeof featureCard>;
</script>

<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import ArrowRight from "$icon/arrow-right";

	interface Props {
		tone?: FeatureCardVariants["tone"];
		icon: Component<SvelteHTMLElements["svg"]>;
		title: string;
		href: string;
		linkLabel?: string;
		children: Snippet;
		demo: Snippet;
		stageClass?: string;
		class?: string;
		style?: string;
	}

	let {
		tone = "paper",
		icon,
		title,
		href,
		linkLabel = "Learn more",
		children,
		demo,
		stageClass,
		class: className,
		style
	}: Props = $props();

	const variants = $derived(featureCard({ tone }));
	const Icon = $derived(icon);
</script>

<article class={variants.root({ class: className })} {style}>
	<div class="flex flex-col gap-md md:py-md">
		<span class={variants.badge()}>
			<Icon class="size-6" aria-hidden="true" />
		</span>
		<h3 class={variants.title()}>{title}</h3>
		<div class="{variants.body()} space-y-sm">
			{@render children()}
		</div>
		<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- external docs -->
		<a {href} class={variants.link()}>
			{linkLabel}
			<ArrowRight class="size-4" aria-hidden="true" />
		</a>
	</div>
	<div class={variants.stage({ class: stageClass })}>
		{@render demo()}
	</div>
	<span
		class="pointer-events-none absolute inset-0 z-10 bg-background-default opacity-(--fade,0)"
		aria-hidden="true"
	></span>
</article>
