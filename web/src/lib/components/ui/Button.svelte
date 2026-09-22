<script module lang="ts">
	import { getContext, setContext } from "svelte";
	import { tv, type VariantProps } from "tailwind-variants";

	export const button = tv({
		base: [
			"inline-flex cursor-pointer items-center justify-center overflow-hidden rounded-l-(--btn-radius-l) rounded-r-(--btn-radius-r) no-underline select-none [--btn-radius-l:var(--btn-radius)] [--btn-radius-r:var(--btn-radius)] [--btn-radius:var(--radius-sm)]",
			"transition-colors duration-150 ease-in-out",
			"hover:no-underline",
			"focus-visible:outline-2 focus-visible:outline-offset-2",
			"disabled:pointer-events-none aria-disabled:pointer-events-none"
		],
		variants: {
			variant: {
				default: [
					"border border-border-default bg-background-default text-foreground-default",
					"hover:bg-background-subtle",
					"focus-visible:outline-border-focus",
					"disabled:border-transparent disabled:bg-background-subtle disabled:text-foreground-subtle",
					"aria-disabled:border-transparent aria-disabled:bg-background-subtle aria-disabled:text-foreground-subtle"
				],
				primary: [
					"border border-border-success bg-background-success-emphasis text-foreground-on-emphasis",
					"hover:bg-background-success-emphasis-hover",
					"focus-visible:outline-background-success-emphasis",
					"disabled:border-transparent disabled:bg-background-success-subtle disabled:text-foreground-success-disabled",
					"aria-disabled:border-transparent aria-disabled:bg-background-success-subtle aria-disabled:text-foreground-success-disabled"
				],
				ghost: [
					"border border-transparent bg-transparent",
					"hover:bg-background-inset",
					"focus-visible:outline-border-focus",
					"disabled:text-foreground-disabled aria-disabled:text-foreground-disabled"
				],
				danger: [
					"border border-border-default bg-background-default text-foreground-danger",
					"hover:bg-background-subtle",
					"focus-visible:outline-foreground-danger",
					"disabled:border-border-subtle disabled:text-foreground-danger-disabled aria-disabled:text-foreground-danger-disabled"
				],
				success: [
					"border border-border-default bg-background-default text-foreground-success",
					"hover:bg-background-subtle",
					"focus-visible:outline-foreground-success",
					"disabled:border-border-subtle disabled:text-foreground-success-disabled aria-disabled:text-foreground-success-disabled"
				],
				warning: [
					"border border-border-default bg-background-default text-foreground-warning",
					"hover:bg-background-subtle",
					"focus-visible:outline-foreground-warning",
					"disabled:border-border-subtle disabled:text-foreground-warning-disabled aria-disabled:text-foreground-warning-disabled"
				]
			},
			size: {
				mini: "min-h-6 gap-2xs px-2xs py-3xs typography-paragraph-mini min-w-xl",
				small: "min-h-7 gap-2xs px-2 py-3xs typography-paragraph-small",
				regular: "min-h-8 gap-1.5 px-sm py-3xs typography-paragraph-regular",
				large: "min-h-9 gap-xs px-sm py-3xs typography-paragraph-large"
			},
			iconSide: {
				left: "",
				right: "",
				none: ""
			},
			insetShadow: {
				true: "",
				false: ""
			}
		},
		compoundVariants: [
			{ size: "mini", iconSide: "left", class: "pl-1" },
			{ size: "mini", iconSide: "right", class: "pr-1" },
			{ size: "small", iconSide: "left", class: "pl-1.75" },
			{ size: "small", iconSide: "right", class: "pr-1.75" },
			{ size: "regular", iconSide: "left", class: "pl-2.25" },
			{ size: "regular", iconSide: "right", class: "pr-2.25" },
			{ size: "large", iconSide: "left", class: "pl-2.75" },
			{ size: "large", iconSide: "right", class: "pr-2.75" },
			{
				variant: ["default", "danger", "success", "warning"],
				insetShadow: true,
				class: [
					"relative z-0 before:absolute before:inset-0 before:-z-10 before:rounded-l-[max(calc(var(--btn-radius-l)-2px),0px)] before:rounded-r-[max(calc(var(--btn-radius-r)-2px),0px)] before:shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-subtle)] before:transition-all before:duration-150 before:content-[''] dark:before:shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-subtle)]",
					"hover:before:shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-strong-hover)]",
					"active:*:translate-y-0.5 active:before:shadow-[inset_0_2px_2px_0_var(--color-shadow-inner-subtle)]",
					"disabled:before:shadow-none disabled:active:*:translate-y-0"
				]
			},
			{
				variant: "primary",
				insetShadow: true,
				class: [
					"relative z-0 before:absolute before:inset-0 before:-z-10 before:rounded-l-[max(calc(var(--btn-radius-l)-2px),0px)] before:rounded-r-[max(calc(var(--btn-radius-r)-2px),0px)] before:shadow-[inset_0_-2px_0_0_var(--color-alpha-dark-25)] before:transition-all before:duration-150 before:content-[''] dark:before:shadow-[inset_0_-2px_0_0_var(--color-alpha-light-25)]",
					"active:*:translate-y-0.5 active:before:shadow-[inset_0_2px_2px_0_var(--color-alpha-dark-50)] dark:active:before:shadow-[inset_0_2px_2px_0_var(--color-alpha-light-50)]",
					"disabled:before:shadow-none disabled:active:*:translate-y-0"
				]
			}
		],
		defaultVariants: {
			variant: "default",
			size: "regular",
			iconSide: "none",
			insetShadow: false
		}
	});

	export const buttonIcon = tv({
		base: "shrink-0",
		variants: {
			size: {
				mini: "size-3",
				small: "size-3.5",
				regular: "size-3.5",
				large: "size-4"
			}
		},
		defaultVariants: {
			size: "regular"
		}
	});

	export type ButtonVariants = VariantProps<typeof button>;
	export type ButtonIconVariants = VariantProps<typeof buttonIcon>;

	const BUTTON_ICON_SIZE = Symbol("button-icon-size");

	export const setButtonIconSize = (size: () => ButtonIconVariants["size"]) =>
		setContext(BUTTON_ICON_SIZE, size);

	export const getButtonIconSize = () =>
		getContext<(() => ButtonIconVariants["size"]) | undefined>(BUTTON_ICON_SIZE);
</script>

<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { Component, Snippet } from "svelte";
	import type {
		HTMLAnchorAttributes,
		HTMLButtonAttributes,
		SvelteHTMLElements
	} from "svelte/elements";
	import Spinner from "$lib/components/ui/Spinner.svelte";

	interface Props extends Omit<
		HTMLAnchorAttributes & HTMLButtonAttributes,
		"class" | "children"
	> {
		variant?: ButtonVariants["variant"];
		size?: ButtonVariants["size"];
		insetShadow?: boolean;
		href?: ResolvedPathname;
		type?: "button" | "submit" | "reset";
		disabled?: boolean;
		icon?: Component<SvelteHTMLElements["svg"]>;
		iconSide?: "left" | "right";
		class?: string;
		loading?: boolean;
		spinnerClass?: string;
		ref?: HTMLAnchorElement | HTMLButtonElement;
		children?: Snippet;
	}

	let {
		variant = "default",
		size = "regular",
		insetShadow = false,
		href,
		type = "button",
		disabled = false,
		icon,
		iconSide = "left",
		class: className,
		loading = false,
		spinnerClass,
		ref = $bindable(),
		children,
		...rest
	}: Props = $props();

	const classes = $derived(
		button({
			variant,
			size,
			insetShadow,
			iconSide: icon && children ? iconSide : "none",
			class: className
		})
	);
	const spinnerClasses = $derived(buttonIcon({ size, class: spinnerClass }));
	const iconClasses = $derived(buttonIcon({ size }));
	const Icon = $derived(icon);

	setButtonIconSize(() => size);
</script>

{#snippet content()}
	<!-- the transition matches the ::before shadow's so both halves of the press ease together. -->
	<span
		class="inline-flex min-w-0 items-center justify-center gap-[inherit] transition-transform duration-150 ease-in-out"
	>
		{#if loading}
			<Spinner class={spinnerClasses} />
		{:else}
			{#if Icon && iconSide == "left"}
				<Icon class={iconClasses} aria-hidden="true" />
			{/if}
			{#if children}
				{@render children()}
			{/if}
			{#if Icon && iconSide == "right"}
				<Icon class={iconClasses} aria-hidden="true" />
			{/if}
		{/if}
	</span>
{/snippet}

{#if href}
	<a
		bind:this={ref}
		{href}
		class={classes}
		data-variant={variant}
		aria-disabled={disabled || loading ? "true" : undefined}
		tabindex={disabled ? -1 : undefined}
		{...rest}
	>
		{@render content()}
	</a>
{:else}
	<button
		bind:this={ref}
		{type}
		disabled={disabled || loading}
		class={classes}
		data-variant={variant}
		aria-busy={loading}
		{...rest}
	>
		{@render content()}
	</button>
{/if}
