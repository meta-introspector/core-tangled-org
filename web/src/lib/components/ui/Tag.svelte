<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const tag = tv({
		base: "inline-flex items-center gap-2xs rounded-sm leading-none select-none",
		variants: {
			color: {
				default:
					"border border-border-default bg-background-default text-foreground-default",
				gray: "border border-transparent bg-background-inset text-foreground-default",
				highlight:
					"border border-transparent bg-background-highlight text-foreground-highlight",
				success:
					"border border-transparent bg-background-success-subtle text-foreground-success-strong",
				danger: "border border-transparent bg-background-danger-subtle text-foreground-danger-strong",
				warning:
					"border border-transparent bg-background-warning-subtle text-foreground-warning",
				info: "border border-transparent bg-background-info-subtle text-foreground-info-strong"
			},
			size: {
				mini: "px-2xs py-xs typography-paragraph-mini font-medium",
				small: "px-2xs py-xs typography-paragraph-small font-medium",
				regular: "px-xs py-sm typography-paragraph-regular",
				large: "gap-xs px-xs py-sm typography-paragraph-large"
			}
		},
		defaultVariants: {
			color: "default",
			size: "small"
		}
	});

	export type TagVariants = VariantProps<typeof tag>;
</script>

<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import type { HTMLAttributes } from "svelte/elements";

	interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "class" | "children"> {
		color?: TagVariants["color"];
		size?: TagVariants["size"];
		icon?: Component<SvelteHTMLElements["svg"]>;
		class?: string;
		iconClass?: string;
		children?: Snippet;
	}

	let {
		color = tag.defaultVariants.color,
		size = tag.defaultVariants.size,
		icon,
		class: className,
		iconClass,
		children,
		...rest
	}: Props = $props();

	const classes = $derived(tag({ color, size, class: className }));
	const Icon = $derived(icon);
	const iconSize = $derived(size === "small" ? "size-3" : "size-3.5");
</script>

<span class={classes} {...rest}>
	{#if Icon}
		<Icon class="mt-px {iconSize} {iconClass}" aria-hidden="true" />
	{/if}
	{#if children}
		{@render children()}
	{/if}
</span>
