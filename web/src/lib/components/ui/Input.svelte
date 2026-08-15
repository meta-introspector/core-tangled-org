<script lang="ts">
	// inputField and InputTag live in ./inputField, and that file owns what both renderings read.
	// re-exporting them from here trips eslint's no-import-assign rule on module scripts.
	import type { Component, Snippet } from "svelte";
	import type { HTMLInputAttributes, SvelteHTMLElements } from "svelte/elements";
	import {
		inputField,
		type InputFieldVariants,
		type InputTag,
		type TagCommitKey
	} from "./inputField";
	import Spinner from "./Spinner.svelte";
	import TagInput from "./TagInput.svelte";

	interface Props extends Omit<HTMLInputAttributes, "class" | "value" | "size" | "list"> {
		value?: string;
		size?: InputFieldVariants["size"];
		error?: boolean;
		disabled?: boolean;
		loading?: boolean;
		iconLeft?: Component<SvelteHTMLElements["svg"]>;
		iconRight?: Component<SvelteHTMLElements["svg"]>;
		suffix?: string;
		element?: HTMLInputElement;
		class?: string;
		/** turns the field into a token editor. the field still takes a draft, but each committed
		 *  value lands as a removable chip beside the caret. the box and the states stay the same,
		 *  so use this prop when a single value is not sufficient. */
		rich?: boolean;
		// rich only
		/** two-way binding for the tokens the field holds. a bare `value` renders as a tag, and a
		 *  `field` makes it a filter. */
		tags?: InputTag[];
		/** hard limit on the number of tags. the native `max` attribute still applies to the plain
		 *  input. */
		maxTags?: number;
		/** sets what commits the draft: Enter, a typed space, a typed comma, or any mix of them.
		 *  Enter alone is the default. the characters set here also split a pasted value. */
		commitOn?: TagCommitKey[];
		allowDuplicates?: boolean;
		/** checks a candidate value before it becomes a chip. return a string to say why it failed. */
		validate?: (value: string) => boolean | string;
		/** typeahead source. the field drops anything already added from the list. */
		suggestions?: InputTag[];
		/** override filtering, for example to query a server. `suggestions` then renders exactly
		 *  as given. */
		onSearch?: (query: string) => void;
		onAdd?: (tag: InputTag) => void;
		onRemove?: (tag: InputTag) => void;
		/** persistent helper text. a rejection message cross-fades over it. */
		hint?: string;
		emptyLabel?: string;
		label?: string;
		panelClass?: string;
		/** the body of a chip. this is where a User, a ColorBall, or an avatar stack goes. */
		tag?: Snippet<[InputTag]>;
		/** the body of a suggestion row. it defaults to the rendering used for the chip. */
		suggestion?: Snippet<[InputTag]>;
	}

	let {
		value = $bindable(""),
		size = "regular",
		error = false,
		disabled = false,
		loading = false,
		iconLeft,
		iconRight,
		suffix,
		element = $bindable(),
		class: className,
		rich = false,
		tags = $bindable([]),
		maxTags,
		commitOn,
		allowDuplicates,
		validate,
		suggestions,
		onSearch,
		onAdd,
		onRemove,
		hint,
		emptyLabel,
		label,
		panelClass,
		tag,
		suggestion,
		...rest
	}: Props = $props();

	const classes = $derived(inputField({ size, error, disabled, class: className }));
	const iconSize = $derived(size === "large" ? "size-5" : "size-4");
</script>

{#if rich}
	<TagInput
		bind:tags
		bind:value
		bind:element
		{size}
		{error}
		{disabled}
		{loading}
		{iconLeft}
		{maxTags}
		{commitOn}
		{allowDuplicates}
		{validate}
		{suggestions}
		{onSearch}
		{onAdd}
		{onRemove}
		{hint}
		{emptyLabel}
		{label}
		{panelClass}
		{tag}
		{suggestion}
		class={className}
		{...rest}
	/>
{:else}
	<div class={classes}>
		{#if iconLeft}
			{@const IconLeft = iconLeft}
			<IconLeft class="{iconSize} shrink-0 text-foreground-subtle" aria-hidden="true" />
		{/if}
		<input
			bind:this={element}
			bind:value
			{disabled}
			aria-invalid={error}
			aria-busy={loading}
			aria-label={label}
			class="mt-px min-w-0 flex-1 bg-transparent outline-none placeholder:text-foreground-placeholder disabled:cursor-not-allowed"
			{...rest}
		/>
		{#if suffix}
			<span class="shrink-0 text-foreground-muted select-none">{suffix}</span>
		{/if}
		{#if loading}
			<Spinner class="{iconSize} shrink-0" />
		{:else if iconRight}
			{@const IconRight = iconRight}
			<IconRight class="{iconSize} shrink-0 text-foreground-subtle" aria-hidden="true" />
		{/if}
	</div>
{/if}
