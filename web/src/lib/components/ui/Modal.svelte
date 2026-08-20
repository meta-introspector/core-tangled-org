<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const modal = tv({
		slots: {
			panel: "m-auto w-[95%] popover-transition space-y-4 rounded-lg border border-border-default bg-background-default p-4 text-foreground-default shadow-lg backdrop:bg-black/40",
			title: "typography-paragraph-large font-semibold",
			description: "typography-paragraph-small text-foreground-subtle",
			footer: "flex gap-2"
		},
		variants: {
			size: {
				regular: { panel: "md:w-96" },
				wide: { panel: "md:w-lg" }
			}
		},
		defaultVariants: {
			size: "regular"
		}
	});

	export type ModalVariants = VariantProps<typeof modal>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		open?: boolean;
		title?: string;
		description?: string;
		size?: ModalVariants["size"];
		class?: string;
		children: Snippet;
		footer?: Snippet;
	}

	let {
		open = $bindable(false),
		title,
		description,
		size = "regular",
		class: className,
		children,
		footer
	}: Props = $props();

	const classes = $derived(modal({ size }));

	let panel = $state<HTMLDivElement>();

	$effect(() => {
		if (!panel) return;
		const shown = panel.matches(":popover-open");
		if (open && !shown) panel.showPopover();
		else if (!open && shown) panel.hidePopover();
	});

	const onToggle = (event: ToggleEvent) => {
		open = event.newState === "open";
	};
</script>

<div
	bind:this={panel}
	popover="auto"
	ontoggle={onToggle}
	class={classes.panel({ class: className })}
>
	{#if title || description}
		<div>
			{#if title}<p class={classes.title()}>{title}</p>{/if}
			{#if description}<p class={classes.description()}>{description}</p>{/if}
		</div>
	{/if}

	{@render children()}

	{#if footer}
		<div class={classes.footer()}>{@render footer()}</div>
	{/if}
</div>
