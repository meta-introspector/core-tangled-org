<script module lang="ts">
	import { lineNumbers } from "#lib/components/repo/lineAnchor.ts";

	export interface CodeReference {
		key: string;
		path: string;
		lines?: { start: number; end?: number };
	}

	export interface CommentFormApi {
		insert: (text: string) => void;
	}

	const referenceRange = (lines: CodeReference["lines"]) =>
		lines && lineNumbers({ start: lines.start, end: lines.end ?? lines.start });
</script>

<script lang="ts">
	import { onMount } from "svelte";
	import Code from "$icon/code";
	import ArrowUp from "$icon/arrow-up";
	import Eye from "$icon/eye";
	import Pin from "$icon/pin";
	import EyeFilled from "#lib/components/icons/EyeFilled.svelte";
	import PinFilled from "#lib/components/icons/PinFilled.svelte";
	import ImagePlus from "$icon/image-plus";
	import X from "$icon/x";
	import type { PendingImage } from "#lib/api/markupBlobs.ts";
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import { applyEdit, insertInline } from "#lib/components/ui/markdownFormat.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Kbd from "#lib/components/ui/Kbd.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { isMac, keyLabel } from "#lib/components/ui/keyLabels.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import type { MarkupContext } from "#lib/markup/index.ts";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		currentCommit?: string;
		markup: MarkupContext;
		value?: string;
		pinToCommit?: boolean;
		allowPinToCommit?: boolean;
		references?: CodeReference[];
		onremovereference?: (reference: CodeReference) => void;
		placeholder?: string;
		disabled?: boolean;
		owner?: string;
		onsubmit?: (
			body: string,
			mentions: MarkdownMention[],
			commit: string | undefined,
			pending: PendingImage[]
		) => void | Promise<void>;
	}

	let {
		currentCommit = "",
		markup,
		value = $bindable(""),
		pinToCommit = $bindable(false),
		allowPinToCommit = true,
		references = [],
		onremovereference,
		placeholder = "Write your comment here",
		disabled = false,
		owner,
		onsubmit
	}: Props = $props();

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const body = value.trim();
		if (!body) return;
		await onsubmit?.(
			body,
			await editor!.resolveMentions(),
			pinToCommit ? currentCommit : undefined,
			pending
		);
		// cleared only once the handler resolves, so a failed write doesn't eat what was typed
		value = "";
		pending = [];
		preview = false;
	});

	const short = (hash: string) => hash.slice(0, 8);

	const pinnable = $derived(allowPinToCommit && references.length === 0);
	const pinLabel = $derived(`Comment on ${short(currentCommit)}`);
	const sendLabel = $derived(pinnable && pinToCommit ? pinLabel : "Comment");

	let field = $state<HTMLTextAreaElement>();
	let editor = $state<ReturnType<typeof MarkdownEditor>>();
	let preview = $state(false);
	let pending = $state<PendingImage[]>([]);

	$effect(() => {
		const el = field;
		if (!el) return;
		void value;
		el.style.height = "auto";
		el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
	});

	let mac = $state(false);
	onMount(() => {
		mac = isMac();
	});

	export const insert: CommentFormApi["insert"] = (text) => {
		const el = field;
		if (!el || el.disabled) return;
		const selection = { value: el.value, start: el.selectionStart, end: el.selectionEnd };
		applyEdit(el, insertInline(selection, text));
	};

	const inert = $derived(disabled || publish.loading || value.trim() === "");
</script>

{#snippet toggle(
	icon: Component<SvelteHTMLElements["svg"]>,
	pressedIcon: Component<SvelteHTMLElements["svg"]>,
	label: string,
	pressed: boolean,
	onclick: () => void,
	off: boolean
)}
	<Tooltip content={label} group>
		<Button
			variant="ghost"
			size="small"
			icon={pressed ? pressedIcon : icon}
			aria-label={label}
			aria-pressed={pressed}
			class={pressed
				? "bg-background-info-subtle text-foreground-info-strong inset-ring inset-ring-foreground-info hover:bg-background-info-subtle-hover hover:inset-ring-foreground-info-strong forced-colors:outline forced-colors:-outline-offset-1"
				: undefined}
			disabled={off}
			{onclick}
		/>
	</Tooltip>
{/snippet}

{#snippet pin()}
	{@render toggle(
		Pin,
		PinFilled,
		pinLabel,
		pinToCommit,
		() => (pinToCommit = !pinToCommit),
		disabled || publish.loading
	)}
{/snippet}

{#snippet actions()}
	<div class="flex items-center justify-between gap-md px-1.5 pb-1.5 pointer-coarse:hidden">
		<div class="flex shrink-0 items-center gap-3xs">
			{@render toggle(
				Eye,
				EyeFilled,
				"Preview",
				preview,
				() => (preview = !preview),
				disabled || publish.loading || (!preview && value.trim() === "")
			)}
			{#if owner}
				<Tooltip content="Attach images" group>
					<Button
						variant="ghost"
						size="small"
						icon={ImagePlus}
						aria-label="Attach images"
						disabled={disabled || publish.loading || preview}
						onclick={() => editor?.pickImages()}
					/>
				</Tooltip>
			{/if}
		</div>
		<div class="flex shrink-0 items-center gap-xs">
			{#if pinnable}
				{@render pin()}
			{/if}
			<Tooltip bubbleClass="pt-1" group>
				{#snippet content()}
					<span class="flex items-center gap-xs">
						{sendLabel}
						<span class="flex items-center gap-3xs">
							<Kbd inverted>{keyLabel("mod", mac)}</Kbd>
							<Kbd inverted>{keyLabel("enter", mac)}</Kbd>
						</span>
					</span>
				{/snippet}
				<Button
					type="submit"
					variant="primary"
					size="small"
					icon={ArrowUp}
					aria-label={sendLabel}
					aria-keyshortcuts={mac ? "Meta+Enter" : "Control+Enter"}
					loading={publish.loading}
					disabled={inert}
				/>
			</Tooltip>
		</div>
	</div>
{/snippet}

{#snippet composer()}
	<div class="@container [&_textarea]:resize-none">
		<MarkdownEditor
			bind:this={editor}
			testid="reviewComment"
			{markup}
			{owner}
			bind:pending
			{placeholder}
			bind:value
			bind:preview
			toolbar="selection"
			bind:element={field}
			disabled={disabled || publish.loading}
			trailing={actions}
		/>
	</div>
	<div class="hidden items-center gap-xs pointer-coarse:flex">
		{#if pinnable}
			{@render pin()}
		{/if}
		<Button
			type="submit"
			size="small"
			class="flex-1"
			loading={publish.loading}
			disabled={inert}
		>
			Send comment
		</Button>
	</div>
{/snippet}

<form onsubmit={publish.run} class="flex flex-col gap-xs">
	{#if references.length > 0}
		<LayerCard class={disabled ? "ring-border-disabled" : undefined}>
			<ul>
				{#each references as reference (reference.key)}
					{@const range = referenceRange(reference.lines)}
					<li class="flex h-10 items-center gap-xs px-1.5 typography-paragraph-small">
						<Code class="size-3.5 shrink-0 text-foreground-subtle" aria-hidden="true" />
						<span class="min-w-0 truncate text-foreground-default">
							{reference.path}
						</span>
						{#if range}
							<span class="shrink-0 text-foreground-muted">{range}</span>
						{/if}
						{#if onremovereference}
							<Button
								variant="ghost"
								size="small"
								icon={X}
								class="ml-auto size-9 text-foreground-muted"
								aria-label="Remove {reference.path}"
								{disabled}
								onclick={() => onremovereference?.(reference)}
							/>
						{/if}
					</li>
				{/each}
			</ul>

			{@render composer()}
		</LayerCard>
	{:else}
		{@render composer()}
	{/if}

	<ErrorAlert label={publish.error} />
</form>
