<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const formStep = tv({
		slots: {
			root: "relative flex gap-4 pl-6",
			marker: "absolute -left-3 flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted",
			body: "flex-1",
			title: "typography-paragraph-large font-medium text-foreground-default",
			description: "mb-4 typography-paragraph-small text-foreground-subtle"
		},
		variants: {
			connected: {
				true: { root: "border-l border-border-default" },
				false: { root: "" }
			},
			spacing: {
				regular: { root: "pb-10" },
				none: { root: "" }
			},
			markerAlign: {
				top: { marker: "top-0" },
				middle: { marker: "top-1/2 -translate-y-1/2" }
			}
		},
		defaultVariants: {
			connected: true,
			spacing: "regular",
			markerAlign: "top"
		}
	});

	export type FormStepVariants = VariantProps<typeof formStep>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		step: number;
		title: string;
		description?: string;
		connected?: FormStepVariants["connected"];
		spacing?: FormStepVariants["spacing"];
		class?: string;
		children: Snippet;
	}

	let {
		step,
		title,
		description,
		connected,
		spacing,
		class: className,
		children
	}: Props = $props();

	const slot = $derived(formStep({ connected, spacing }));
</script>

<div class={slot.root({ class: className })}>
	<div class={slot.marker()}>{step}</div>
	<div class={slot.body()}>
		<h2 class={slot.title()}>{title}</h2>
		{#if description}
			<p class={slot.description()}>{description}</p>
		{/if}
		{@render children()}
	</div>
</div>
