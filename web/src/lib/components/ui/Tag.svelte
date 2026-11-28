<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const tag = tv({
		base: "tngl-badge inline-flex w-fit max-w-full shrink-0 items-center gap-2xs rounded-full font-medium whitespace-nowrap select-none",
		variants: {
			color: {
				default: "bg-background-default text-foreground-default edge-ring-inset",
				inset: "bg-background-inset text-foreground-default",
				muted: "bg-alpha-dark-5 text-foreground-default dark:bg-background-inset",
				highlight: "bg-background-highlight text-foreground-highlight",
				success: "bg-background-success-subtle text-foreground-success-strong",
				danger: "bg-background-danger-subtle text-foreground-danger-strong",
				warning: "bg-background-warning-subtle text-foreground-warning",
				info: "bg-background-info-subtle text-foreground-info-strong"
			},
			size: {
				mini: "px-xs typography-paragraph-mini",
				small: "px-xs py-3xs typography-paragraph-small",
				regular: "px-sm py-3xs typography-paragraph-regular",
				large: "gap-xs px-sm py-2xs typography-paragraph-large"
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
		truncate?: boolean;
		children?: Snippet;
	}

	let {
		color = tag.defaultVariants.color,
		size = tag.defaultVariants.size,
		icon,
		class: className,
		iconClass,
		truncate = false,
		children,
		...rest
	}: Props = $props();

	const Icon = $derived(icon);
	const compact = $derived(size === "mini" || size === "small");
	const classes = $derived(
		tag({ color, size, class: [Icon && (compact ? "pl-1.5" : "pl-xs"), className] })
	);
	const iconSize = $derived(compact ? "size-3" : "size-3.5");
</script>

<span class={classes} {...rest} data-color={color}>
	{#if Icon}
		<span class="flex h-lh shrink-0 items-center justify-center">
			<Icon class="{iconSize} {iconClass}" aria-hidden="true" />
		</span>
	{/if}
	{#if children && truncate}
		<span class="min-w-0 truncate">{@render children()}</span>
	{:else if children}
		{@render children()}
	{/if}
</span>
