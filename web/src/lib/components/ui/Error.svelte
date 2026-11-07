<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const error = tv({
		slots: {
			root: "overflow-hidden rounded-md bg-background-danger-subtle text-foreground-danger edge-ring ring-border-danger dark:bg-background-danger-subtle/20 dark:ring-border-danger/60",
			header: "flex items-center gap-xs",
			icon: "shrink-0",
			label: "min-w-0",
			toggle: "flex w-full cursor-pointer items-center gap-xs border-t border-border-danger text-foreground-danger select-none hover:text-foreground-danger-strong dark:border-border-danger/60",
			chevron: "shrink-0 transition-transform",
			body: "border-t border-border-danger typography-monospace-regular text-foreground-danger-strong dark:border-border-danger/60"
		},
		variants: {
			size: {
				small: {
					header: "px-sm py-xs typography-paragraph-small",
					icon: "size-3.5",
					toggle: "px-sm py-xs typography-paragraph-small",
					chevron: "size-3.5",
					body: "px-sm py-xs typography-paragraph-small"
				},
				large: {
					header: "px-md py-sm typography-paragraph-large",
					icon: "size-4",
					toggle: "px-md py-sm typography-paragraph-small",
					chevron: "size-3.5",
					body: "px-md py-sm typography-paragraph-small"
				}
			}
		},
		defaultVariants: {
			size: "small"
		}
	});

	export type ErrorVariants = VariantProps<typeof error>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";
	import OctagonAlert from "$icon/octagon-alert";
	import ChevronRight from "$icon/chevron-right";

	interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "class" | "children"> {
		/** The error message shown next to the icon; renders nothing when absent. */
		label?: string;
		size?: ErrorVariants["size"];
		class?: string;
		/** Optional collapsible content revealed by a "Show code" toggle. */
		children?: Snippet;
		action?: Snippet;
	}

	let { label, size = "small", class: className, children, action, ...rest }: Props = $props();

	let open = $state(false);
	$effect(() => {
		if (!label) open = false;
	});

	const classes = $derived(error({ size }));
</script>

{#if label}
	<div class={classes.root({ class: className })} role="alert" data-testid="errorAlert" {...rest}>
		<div class={classes.header()}>
			<OctagonAlert class={classes.icon()} aria-hidden="true" />
			<span class={classes.label()}>{label}</span>
			{#if action}
				<span class="ml-auto shrink-0">{@render action()}</span>
			{/if}
		</div>

		{#if children}
			<button type="button" class={classes.toggle()} onclick={() => (open = !open)}>
				<ChevronRight
					class="{classes.chevron()} {open ? 'rotate-90' : ''}"
					aria-hidden="true"
				/>
				<span>Show code</span>
			</button>
			{#if open}
				<div class={classes.body()}>
					{@render children()}
				</div>
			{/if}
		{/if}
	</div>
{/if}
