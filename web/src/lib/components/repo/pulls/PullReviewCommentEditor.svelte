<script lang="ts">
	import { untrack, type Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import X from "$icon/x";
	import { createAction } from "$lib/action.svelte";
	import { type MarkupContext } from "$lib/markup";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import MarkdownEditor from "$lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";

	interface Props {
		body?: string;
		markup: MarkupContext;
		rows?: number;
		placeholder?: string;
		submitLabel: string;
		submitIcon: Component<SvelteHTMLElements["svg"]>;
		onsubmit: (body: string) => Promise<void>;
		oncancel?: () => void;
	}

	let {
		body: initialBody = "",
		markup,
		rows = 6,
		placeholder,
		submitLabel,
		submitIcon,
		onsubmit,
		oncancel
	}: Props = $props();

	let body = $state(untrack(() => initialBody));
	let tab = $state<"write" | "preview">("write");

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (body.trim() === "") return;
		await onsubmit(body);
		body = "";
	});
	const canSubmit = $derived(body.trim() !== "" && !publish.loading);
</script>

<form onsubmit={publish.run} class="flex flex-col gap-xs">
	<MarkdownEditor
		name="body"
		{rows}
		{placeholder}
		{markup}
		transparent
		bind:value={body}
		bind:tab
		disabled={publish.loading}
	/>

	<ErrorAlert label={publish.error} />
	<div class="flex items-center gap-xs">
		<Button
			type="submit"
			variant="primary"
			icon={publish.loading ? Spinner : submitIcon}
			disabled={!canSubmit}
		>
			{submitLabel}
		</Button>
		{#if oncancel}
			<Button
				type="button"
				variant="default"
				icon={X}
				disabled={publish.loading}
				onclick={oncancel}
			>
				Cancel
			</Button>
		{/if}
	</div>
</form>
