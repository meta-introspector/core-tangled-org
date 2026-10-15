<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pill = tv({
		base: "inline-flex items-center gap-2xs rounded-full leading-none select-none",
		variants: {
			tone: {
				default: "bg-background-default text-foreground-default edge-ring-inset",
				neutral: "bg-background-inset text-foreground-default",
				info: "bg-background-info-subtle text-foreground-info-strong",
				success: "bg-background-success-subtle text-foreground-success-strong",
				warning: "bg-background-warning-subtle text-foreground-warning",
				danger: "bg-background-danger-subtle text-foreground-danger-strong",
				highlight: "bg-background-highlight text-foreground-highlight"
			},
			size: {
				small: "px-xs py-3xs typography-paragraph-small",
				regular: "gap-xs px-sm py-2xs typography-paragraph-regular"
			}
		},
		defaultVariants: {
			tone: "default",
			size: "small"
		}
	});

	export type PillVariants = VariantProps<typeof pill>;
</script>

<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { HTMLAttributes, SvelteHTMLElements } from "svelte/elements";

	interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "class" | "children"> {
		tone?: PillVariants["tone"];
		size?: PillVariants["size"];
		icon?: Component<SvelteHTMLElements["svg"]>;
		class?: string;
		iconClass?: string;
		children?: Snippet;
	}

	let {
		tone = pill.defaultVariants.tone,
		size = pill.defaultVariants.size,
		icon,
		class: className,
		iconClass,
		children,
		...rest
	}: Props = $props();

	const classes = $derived(pill({ tone, size, class: className }));
	const Icon = $derived(icon);
	const iconSize = $derived(size === "regular" ? "size-3.5" : "size-3");
</script>

<span class={classes} {...rest}>
	{#if Icon}
		<Icon class="mt-px {iconSize} {iconClass}" aria-hidden="true" />
	{/if}
	{#if children}
		{@render children()}
	{/if}
</span>
