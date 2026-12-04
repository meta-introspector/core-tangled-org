<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLInputAttributes } from "svelte/elements";
	import { tv } from "tailwind-variants";

	const toggle = tv({
		slots: {
			label: "items-center gap-xs",
			input: [
				"absolute inset-0 size-full cursor-pointer appearance-none rounded-full bg-background-muted",
				"checked:bg-foreground-default",
				"enabled:hover:bg-background-strong checked:enabled:hover:bg-foreground-muted",
				"focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus",
				"disabled:cursor-not-allowed disabled:bg-background-inset checked:disabled:bg-foreground-disabled"
			],
			thumb: [
				"pointer-events-none absolute size-sm rounded-full bg-background-default",
				"motion-safe:transition-transform motion-safe:duration-150"
			],
			text: ""
		},
		variants: {
			layout: {
				inline: { label: "inline-flex", text: "whitespace-nowrap" },
				block: { label: "flex w-full", text: "min-w-0 flex-1" }
			},
			size: {
				small: { label: "min-h-7 typography-paragraph-small" },
				regular: { label: "" }
			},
			disabled: {
				true: { label: "cursor-not-allowed text-foreground-disabled" },
				false: { label: "cursor-pointer" }
			}
		},
		defaultVariants: {
			layout: "inline",
			size: "regular"
		}
	});

	interface Props extends Omit<
		HTMLInputAttributes,
		"type" | "class" | "checked" | "children" | "size"
	> {
		checked?: boolean;
		disabled?: boolean;
		layout?: "inline" | "block";
		size?: "small" | "regular";
		class?: string;
		children?: Snippet;
	}

	let {
		checked = $bindable(false),
		disabled = false,
		layout = "inline",
		size = "regular",
		class: className,
		children,
		...rest
	}: Props = $props();

	const classes = $derived(toggle({ layout, size, disabled }));
</script>

<label class={classes.label({ class: className })}>
	<span class="relative inline-flex h-md w-2xl shrink-0">
		<input
			type="checkbox"
			role="switch"
			bind:checked
			{disabled}
			class={classes.input()}
			{...rest}
		/>
		<span class={["thumb", classes.thumb()]} aria-hidden="true"></span>
	</span>
	{#if children}
		<span class={classes.text()}>{@render children()}</span>
	{/if}
</label>

<style>
	.thumb {
		--thumb-inset: calc((var(--spacing-md) - var(--spacing-sm)) / 2);
		top: var(--thumb-inset);
		left: var(--thumb-inset);
	}

	input:checked + .thumb {
		translate: calc(var(--spacing-2xl) - var(--spacing-md));
	}

	@media (forced-colors: active) {
		input,
		.thumb {
			forced-color-adjust: none;
		}

		input {
			color: ButtonText;
			border: 1px solid currentColor;
			background: ButtonFace;
		}

		input:checked {
			background: currentColor;
		}

		input:disabled {
			color: GrayText;
		}

		input:focus-visible {
			outline-color: Highlight;
		}

		.thumb {
			background: ButtonText;
		}

		input:disabled + .thumb {
			background: GrayText;
		}

		input:checked + .thumb {
			background: ButtonFace;
		}
	}
</style>
