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
	import { tv } from "tailwind-variants";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import LayerCard from "$lib/components/ui/LayerCard.svelte";
	import LayerCardSecondary from "$lib/components/ui/LayerCardSecondary.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";

	interface Props {
		currentCommit?: string;
		value?: string;
		pinToCommit?: boolean;
		allowPinToCommit?: boolean;
		references?: CodeReference[];
		onremovereference?: (reference: CodeReference) => void;
		placeholder?: string;
		disabled?: boolean;
		onsubmit?: (body: string, commit?: string) => void | Promise<void>;
	}

	let {
		currentCommit = "",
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
		await onsubmit?.(body, pinToCommit ? currentCommit : undefined);
		// cleared only once the handler resolves, so a failed write doesn't eat what was typed
		value = "";
	});

	const lines = $derived(value.split("\n").length);
	const grown = $derived(lines > 1);

	const composerLayout = tv({
		slots: {
			container: "flex",
			textarea: "min-w-0 flex-1",
			button: "",
			frame: ""
		},
		variants: {
			grown: {
				true: {
					container: "flex-col",
					textarea: "rounded-b-none",
					button: "-mt-px h-9 w-full rounded-t-none disabled:border-border-default disabled:bg-background-default"
				},
				false: {
					container: "items-stretch",
					textarea: "rounded-r-none",
					button: "-ml-px w-9.5 self-stretch [--btn-radius-l:0px] disabled:border-border-default disabled:bg-background-default"
				}
			},
			disabled: {
				true: { frame: "border-border-disabled" },
				false: { frame: "" }
			}
		}
	});

	const composerClasses = $derived(composerLayout({ grown, disabled }));

	const pinnable = $derived(allowPinToCommit && references.length === 0);
	const framed = $derived(references.length > 0 || pinnable);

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

{#snippet composer()}
	<div class={composerClasses.container()}>
		<Textarea
			bind:value
			bind:element={field}
			{placeholder}
			disabled={disabled || publish.loading}
			size="unsized"
			rows={1}
			onkeydown={handleKeydown}
			class={composerClasses.textarea()}
		/>
		{#if grown}
			<Button
				type="submit"
				icon={SendHorizontal}
				iconSide="right"
				size="small"
				class={composerClasses.button()}
				loading={publish.loading}
				disabled={inert}
			>
				Send comment
			</Button>
		{:else}
			<Button
				type="submit"
				icon={SendHorizontal}
				size="small"
				aria-label="Send comment"
				class={composerClasses.button()}
				loading={publish.loading}
				disabled={inert}
			/>
		{/if}
	</div>
{/snippet}

<form onsubmit={publish.run} class="flex flex-col gap-xs">
	{#if framed}
		<LayerCard class={composerClasses.frame()}>
			{#if references.length > 0}
				<ul>
					{#each references as reference (reference.key)}
						{@const range = referenceRange(reference.lines)}
						<li class="flex h-10 items-center gap-xs px-1.5 typography-paragraph-small">
							<Code
								class="size-3.5 shrink-0 text-foreground-subtle"
								aria-hidden="true"
							/>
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
			{:else}
				<LayerCardSecondary class="px-1.5 py-0.5">
					<Checkbox bind:checked={pinToCommit} {disabled} class="h-xl">
						<span class="typography-paragraph-small">
							Comment on <span class="typography-monospace-small"
								>{short(currentCommit)}</span
							>
						</span>
					</Checkbox>
				</LayerCardSecondary>
			{/if}

			{@render composer()}
		</LayerCard>
	{:else}
		{@render composer()}
	{/if}

	<ErrorAlert label={publish.error} />
</form>
