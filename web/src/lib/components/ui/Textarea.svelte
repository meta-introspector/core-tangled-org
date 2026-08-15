<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	// this constant sets the height of the field when it is idle. the export lets a
	// different component, such as the preview pane in MarkdownEditor, replace the field
	// and match the same height. this prevents a change in the size of the box when the
	// user moves between the field and the other component.
	export const textareaMinHeight = "min-h-64";

	export const textareaField = tv({
		slots: {
			root: "relative flex items-start gap-1 rounded-sm border bg-background-default transition-colors",
			textarea:
				"flex-1 self-stretch bg-transparent py-2 outline-none placeholder:text-foreground-placeholder read-only:resize-none disabled:cursor-not-allowed disabled:resize-none"
		},
		variants: {
			// the minimum height must be on the textarea element, not on the root element. the
			// resize handle only decreases the size of the textarea. a minimum height on the root
			// would let a user drag the textarea below its own minimum height. this would leave
			// empty space under the field. the `regular` variant aligns with `textareaMinHeight`
			// above, minus 2 pixels, because the border of the root sits outside the textarea. the
			// `small` variant is for short fields, for example an SSH key or a note of one line.
			// there, the full editor minimum height would take too much space in the form.
			size: {
				regular: { textarea: "min-h-63.5" },
				small: { textarea: "min-h-20" }
			},
			error: {
				false: {
					root: "border-border-default focus-within:border-border-strong focus-within:ring-1 focus-within:ring-border-strong"
				},
				true: {
					root: "border-border-danger bg-background-danger-subtle text-foreground-danger focus-within:border-border-focus-danger focus-within:ring-1 focus-within:ring-border-focus-danger",
					textarea: "placeholder:text-foreground-danger"
				}
			},
			disabled: {
				false: "",
				true: {
					root: "cursor-not-allowed border-border-disabled bg-background-subtle text-foreground-muted"
				}
			},
			readonly: {
				false: "",
				true: {
					root: "cursor-default border-border-disabled bg-background-subtle text-foreground-muted"
				}
			},
			resizeable: {
				false: { textarea: "resize-none" },
				true: { textarea: "resize-y" }
			}
		},
		defaultVariants: {
			error: false,
			disabled: false,
			readonly: false,
			size: "regular"
		}
	});

	export type TextareaFieldVariants = VariantProps<typeof textareaField>;
</script>

<script lang="ts">
	import type { Component } from "svelte";
	import type { HTMLTextareaAttributes, SvelteHTMLElements } from "svelte/elements";
	import Spinner from "./Spinner.svelte";

	interface Props extends Omit<HTMLTextareaAttributes, "class" | "value"> {
		value?: string;
		error?: boolean;
		disabled?: boolean;
		loading?: boolean;
		readonly?: boolean;
		resizeable?: boolean;
		size?: TextareaFieldVariants["size"];
		iconLeft?: Component<SvelteHTMLElements["svg"]>;
		iconRight?: Component<SvelteHTMLElements["svg"]>;
		class?: string;
		element?: HTMLTextAreaElement;
	}

	let {
		value = $bindable(""),
		error = false,
		disabled = false,
		loading = false,
		readonly = false,
		resizeable = false,
		size = "regular",
		iconLeft,
		iconRight,
		class: className,
		element = $bindable(),
		...rest
	}: Props = $props();

	const { root, textarea } = $derived(
		textareaField({ error, disabled, readonly, resizeable, size })
	);

	// the root element has no padding for text. this lets the scrollbar and the resize
	// handle sit flush against the border.
	const textareaPadding = $derived(
		[iconLeft ? "" : "pl-2.5", loading ? "pr-[1.875rem]" : iconRight ? "" : "pr-2.5"]
			.filter(Boolean)
			.join(" ")
	);
</script>

<div class={root({ class: className })}>
	{#if iconLeft}
		{@const IconLeft = iconLeft}
		<IconLeft
			class="mt-2.5 mr-1 ml-2.5 size-4 shrink-0 text-foreground-subtle"
			aria-hidden="true"
		/>
	{/if}
	<textarea
		bind:this={element}
		bind:value
		{disabled}
		{readonly}
		aria-invalid={error}
		aria-busy={loading}
		class={textarea({ class: textareaPadding })}
		{...rest}></textarea>
	{#if loading}
		<Spinner class="absolute top-2 right-2.5 size-4" />
	{:else if iconRight}
		{@const IconRight = iconRight}
		<IconRight
			class="mt-2.5 mr-2.5 ml-1 size-4 shrink-0 text-foreground-subtle"
			aria-hidden="true"
		/>
	{/if}
</div>
