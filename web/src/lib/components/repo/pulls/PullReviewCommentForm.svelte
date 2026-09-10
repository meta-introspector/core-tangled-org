<script module lang="ts">
	export interface CodeReference {
		key: string;
		path: string;
		lines?: { start: number; end?: number };
	}

	const referenceRange = (lines: CodeReference["lines"]) => {
		if (!lines) return undefined;
		return lines.end !== undefined && lines.end !== lines.start
			? `${lines.start}-${lines.end}`
			: `${lines.start}`;
	};
</script>

<script lang="ts">
	import type { KeyboardEventHandler } from "svelte/elements";
	import SendHorizontal from "$icon/send-horizontal";
	import Code from "$icon/code";
	import X from "$icon/x";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";

	interface Props {
		currentCommit: string;
		value?: string;
		pinToCommit?: boolean;
		allowPinToCommit?: boolean;
		references?: CodeReference[];
		onremovereference?: (reference: CodeReference) => void;
		placeholder?: string;
		disabled?: boolean;
		onsubmit: (body: string, commit?: string) => void | Promise<void>;
	}

	let {
		currentCommit,
		value = $bindable(""),
		pinToCommit = $bindable(false),
		allowPinToCommit = true,
		references = [],
		onremovereference,
		placeholder = "Write your comment here",
		disabled = false,
		onsubmit
	}: Props = $props();

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const body = value.trim();
		if (!body) return;
		await onsubmit(body, pinToCommit ? currentCommit : undefined);
		// cleared only once the handler resolves, so a failed write doesn't eat what was typed
		value = "";
	});

	const lines = $derived(value.split("\n").length);
	const grown = $derived(lines > 1);

	let field = $state<HTMLTextAreaElement>();

	$effect(() => {
		const el = field;
		if (!el) return;
		void value;
		el.style.height = "auto";
		el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
	});

	const short = (hash: string) => hash.slice(0, 8);

	const inert = $derived(disabled || publish.loading || value.trim() === "");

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
		{#if references.length > 0}
			<ul class="flex flex-col gap-1">
				{#each references as reference (reference.key)}
					{@const range = referenceRange(reference.lines)}
					<li class="flex items-center gap-2 px-1 typography-paragraph-small">
						<Code class="size-4 shrink-0 text-foreground-subtle" aria-hidden="true" />
						<span class="min-w-0 truncate text-foreground-default">
							{reference.path}
						</span>
						{#if range}
							<span class="shrink-0 text-foreground-muted">{range}</span>
						{/if}
						{#if onremovereference}
							<Button
								variant="ghost"
								size="mini"
								icon={X}
								class="ml-auto text-foreground-muted"
								aria-label="Remove {reference.path}"
								{disabled}
								onclick={() => onremovereference?.(reference)}
							/>
						{/if}
					</li>
				{/each}
			</ul>
		{:else if allowPinToCommit}
			<Checkbox bind:checked={pinToCommit} {disabled} class="px-1">
				<span class="typography-paragraph-small">
					Comment on {short(currentCommit)}
				</span>
			</Checkbox>
		{/if}

		<div
			class={[
				"flex items-stretch overflow-hidden rounded-sm border transition-colors",
				disabled
					? "border-border-disabled bg-background-subtle"
					: "border-border-default bg-background-default focus-within:border-border-strong focus-within:ring-1 focus-within:ring-border-strong"
			]}
		>
			<Textarea
				bind:value
				bind:element={field}
				{placeholder}
				disabled={disabled || publish.loading}
				size="unsized"
				rows={1}
				onkeydown={handleKeydown}
				class="min-w-0 flex-1 rounded-none border-0 bg-transparent focus-within:ring-0"
			/>
			{#if !grown}
				<Button
					type="submit"
					variant="ghost"
					size="small"
					icon={SendHorizontal}
					aria-label="Send comment"
					class="self-stretch rounded-none border-0 border-l border-border-default px-2.5"
					loading={publish.loading}
					disabled={inert}
				/>
			{/if}
		</div>

		{#if grown}
			<Button
				type="submit"
				variant="ghost"
				size="small"
				icon={SendHorizontal}
				iconSide="right"
				class="w-full"
				loading={publish.loading}
				disabled={inert}
			>
				Send comment
			</Button>
		{/if}

		<ErrorAlert label={publish.error} />
	</form>
</Card>
