<script lang="ts">
	import type { KeyboardEventHandler } from "svelte/elements";
	import SendHorizontal from "$icon/send-horizontal";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";

	interface Props {
		currentCommit: string;
		pinToCommit?: boolean;
		placeholder?: string;
		disabled?: boolean;
		onsubmit: (body: string, commit?: string) => void | Promise<void>;
	}

	let {
		currentCommit,
		pinToCommit = $bindable(false),
		placeholder = "Write your comment here",
		disabled = false,
		onsubmit
	}: Props = $props();

	let draft = $state("");

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const body = draft.trim();
		if (!body) return;
		await onsubmit(body, pinToCommit ? currentCommit : undefined);
		// cleared only once the handler resolves, so a failed write doesn't eat what was typed
		draft = "";
	});

	const rows = $derived(Math.min(draft.split("\n").length, 4));

	const short = (hash: string) => hash.slice(0, 8);

	// ctrl/cmd+enter submits, mirroring MarkdownEditor's shortcut
	const handleKeydown: KeyboardEventHandler<HTMLTextAreaElement> = (e) => {
		if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
			e.preventDefault();
			e.currentTarget.form?.requestSubmit();
		}
	};
</script>

<Card padding="small" class="drop-shadow-xs">
	<form onsubmit={publish.run} class="flex flex-col gap-2">
		<Textarea
			bind:value={draft}
			{placeholder}
			disabled={disabled || publish.loading}
			size="unsized"
			resizeable
			{rows}
			onkeydown={handleKeydown}
		/>
		<ErrorAlert label={publish.error} />
		<div class="flex items-center justify-between gap-2">
			<Checkbox bind:checked={pinToCommit}>
				<span class="typography-paragraph-small"
					>Comment on <Tag>{short(currentCommit)}</Tag></span
				>
			</Checkbox>
			<Button
				type="submit"
				icon={publish.loading ? Spinner : SendHorizontal}
				aria-label="Comment"
				disabled={disabled || publish.loading || draft.trim() === ""}
			/>
		</div>
	</form>
</Card>
