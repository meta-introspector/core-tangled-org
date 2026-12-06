<script lang="ts">
	import { untrack } from "svelte";
	import CirclePlus from "$icon/circle-plus";
	import Save from "$icon/save";
	import X from "$icon/x";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import AssigneeField from "#lib/components/repo/tickets/AssigneeField.svelte";
	import TargetBranchField from "#lib/components/repo/tickets/TargetBranchField.svelte";
	import type { Person } from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import { type MarkupContext } from "#lib/markup/index.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import type { PendingImage } from "#lib/api/markupBlobs.ts";
	import StaleReload from "#lib/components/ui/StaleReload.svelte";
	import { sameAssignees } from "#lib/components/repo/tickets/AssigneeField.svelte";

	interface Props {
		mentions?: MarkdownMention[];
		markup: MarkupContext;
		owner?: string;
		mode?: "create" | "edit";
		title?: string;
		body?: string;
		bodyPlaceholder?: string;
		targetBranch?: string;
		branches?: string[];
		defaultBranch?: string; // undefined when repo doesn't support git.
		assignees?: Person[];
		assigneeOptions?: Person[];
		canEditAssignee?: boolean;
		submitLabel?: string;
		// the knot refuses a write that changes nothing with a 409
		onsubmit: (changes: {
			edit?: {
				title: string;
				body: string;
				targetBranch?: string;
				pending: PendingImage[];
				mentions: MarkdownMention[];
			};
			assignees?: Person[];
		}) => Promise<void>;
		oncancel: () => void;
	}

	let {
		mentions,
		markup,
		owner,
		mode = "create",
		title: initialTitle = "",
		body: initialBody = "",
		bodyPlaceholder = "Describe your ticket. Markdown is supported.",
		targetBranch: initialTargetBranch,
		branches = [],
		defaultBranch,
		assignees: initialAssignees = [],
		assigneeOptions = [],
		canEditAssignee = false,
		submitLabel,
		onsubmit,
		oncancel
	}: Props = $props();

	let title = $state(untrack(() => initialTitle));
	let body = $state(untrack(() => initialBody));
	let pending = $state<PendingImage[]>([]);
	let editor: ReturnType<typeof MarkdownEditor>;
	let targetBranch = $state(untrack(() => initialTargetBranch));
	let assignees = $state(untrack(() => initialAssignees));
	const submitText = $derived(submitLabel ?? (mode === "edit" ? "Save" : "Create ticket"));
	const editing = $derived(mode === "edit");

	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (title.trim() === "") return;
		const edited =
			title !== initialTitle ||
			body !== initialBody ||
			targetBranch !== initialTargetBranch ||
			pending.length > 0;
		await onsubmit({
			edit: edited
				? { title, body, targetBranch, pending, mentions: await editor.resolveMentions() }
				: undefined,
			assignees: sameAssignees(assignees, initialAssignees) ? undefined : assignees
		});
	});
	const canSubmit = $derived(title.trim() !== "" && !save.loading);
</script>

<form onsubmit={save.run} class="flex flex-col gap-md">
	<Field label="Title" for="ticket-title">
		{#snippet children({ id })}
			<Input
				{id}
				name="title"
				class="font-mono"
				required
				bind:value={title}
				disabled={save.loading}
			/>
		{/snippet}
	</Field>

	{#if canEditAssignee || targetBranch}
		<div class="flex flex-col gap-md sm:flex-row">
			{#if canEditAssignee}
				<Field label="Assignees" for="ticket-assignees" class="min-w-0 flex-1">
					{#snippet children({ id })}
						<AssigneeField
							{id}
							bind:value={assignees}
							people={assigneeOptions}
							disabled={save.loading}
						/>
					{/snippet}
				</Field>
			{/if}
			{#if targetBranch}
				{#if defaultBranch === undefined}
					<ErrorAlert
						label="Target branch can't be changed: this repository doesn't support git"
						class="min-w-0 flex-1"
					/>
				{:else}
					<TargetBranchField
						bind:value={targetBranch}
						{branches}
						{defaultBranch}
						disabled={save.loading}
						class="min-w-0 flex-1"
					/>
				{/if}
			{/if}
		</div>
	{/if}

	<div class={["flex flex-col", editing ? "gap-sm" : "gap-md"]}>
		<div class="flex flex-col gap-1.5">
			<span class="typography-paragraph-small text-foreground-default">Body</span>

			<MarkdownEditor
				bind:this={editor}
				id="ticket-body"
				name="body"
				rows={12}
				placeholder={bodyPlaceholder}
				{mentions}
				{markup}
				bind:value={body}
				{owner}
				bind:pending
				disabled={save.loading}
			/>
		</div>

		<ErrorAlert label={save.error} />
		<StaleReload cause={save.cause} />

		<div class={["flex items-center justify-end", editing ? "gap-1" : "gap-xs"]}>
			<Button
				type="button"
				variant={editing ? "ghost" : "default"}
				icon={editing ? undefined : X}
				disabled={save.loading}
				onclick={oncancel}
			>
				Cancel
			</Button>
			<Button
				type="submit"
				variant={editing ? "default" : "primary"}
				icon={save.loading ? Spinner : editing ? Save : CirclePlus}
				disabled={!canSubmit}
			>
				{submitText}
			</Button>
		</div>
	</div>
</form>
