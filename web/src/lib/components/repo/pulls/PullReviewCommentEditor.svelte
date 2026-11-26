<script lang="ts">
	import { untrack } from "svelte";
	import { createAction } from "#lib/action.svelte.ts";
	import { type MarkupContext } from "#lib/markup/index.ts";
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import type { PendingImage } from "#lib/api/markupBlobs.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";

	interface Props {
		body?: string;
		mentions?: MarkdownMention[];
		markup: MarkupContext;
		placeholder?: string;
		submitLabel: string;
		owner?: string;
		onsubmit: (
			body: string,
			pending: PendingImage[],
			mentions: MarkdownMention[]
		) => Promise<void>;
		oncancel?: () => void;
	}

	let {
		body: initialBody = "",
		mentions,
		markup,
		placeholder,
		submitLabel,
		owner,
		onsubmit,
		oncancel
	}: Props = $props();

	let body = $state(untrack(() => initialBody));
	let pending = $state<PendingImage[]>([]);
	let editor: ReturnType<typeof MarkdownEditor>;

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (body.trim() === "") return;
		await onsubmit(body, pending, await editor.resolveMentions());
		body = "";
		pending = [];
	});
	const canSubmit = $derived(body.trim() !== "" && !publish.loading);
</script>

<form onsubmit={publish.run} class="flex flex-col gap-xs">
	<MarkdownEditor
		bind:this={editor}
		name="body"
		{placeholder}
		{mentions}
		{markup}
		transparent
		fit
		toolbar="selection"
		bind:value={body}
		{owner}
		bind:pending
		disabled={publish.loading}
	/>

	<ErrorAlert label={publish.error} />
	<div class="flex items-center justify-end gap-2xs">
		{#if oncancel}
			<Button
				type="button"
				variant="ghost"
				size="small"
				disabled={publish.loading}
				onclick={oncancel}
			>
				Cancel
			</Button>
		{/if}
		<Button
			type="submit"
			variant="default"
			size="small"
			icon={publish.loading ? Spinner : undefined}
			disabled={!canSubmit}
		>
			{submitLabel}
		</Button>
	</div>
</form>
