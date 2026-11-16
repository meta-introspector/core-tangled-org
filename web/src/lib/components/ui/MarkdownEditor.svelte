<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import { layerCard } from "#lib/components/ui/LayerCard.svelte";
	import { layerCardPrimary } from "#lib/components/ui/LayerCardPrimary.svelte";

	export const markdownEditor = tv({
		slots: {
			root: "flex flex-col",
			toolbar:
				"flex items-center justify-between gap-md border-b border-border-default bg-background-subtle p-2xs",
			// the preview shares the field's grid cell, so once it's in, the cell grows to fit it and
			// the hidden field drops back to its resting height
			body: "relative grid grid-cols-[minmax(0,1fr)] [&:has([data-preview-ready])_textarea]:invisible [&:has([data-preview-ready])_textarea]:h-auto!",
			field: "col-start-1 row-start-1 rounded-none bg-transparent inset-ring-0 focus-within:ring-0 forced-colors:outline-none"
		},
		variants: {
			transparent: {
				true: { root: "bg-transparent" },
				false: { root: "bg-background-default" }
			},
			compact: {
				true: {
					body: "grid-cols-[minmax(0,1fr)_auto] items-end gap-xs",
					field: "min-w-0 flex-1 typography-paragraph-regular [&_textarea]:px-0 [&_textarea]:py-2xs [&_textarea]:placeholder:text-foreground-muted"
				},
				false: {
					root: "overflow-hidden transition-colors",
					field: "typography-paragraph-large"
				}
			},
			layered: {
				true: {
					root: layerCard(),
					toolbar: "border-b-0 bg-transparent p-px",
					body: layerCardPrimary({
						padding: "none"
					})
				},
				false: ""
			},
			disabled: {
				true: "",
				false: ""
			}
		},
		compoundVariants: [
			{ compact: false, layered: false, class: { root: "rounded-md edge-ring" } },
			{
				compact: false,
				disabled: true,
				class: { root: "cursor-not-allowed ring-border-disabled" }
			}
		],
		defaultVariants: {
			transparent: false,
			compact: false,
			layered: false,
			disabled: false
		}
	});

	export type MarkdownEditorVariants = VariantProps<typeof markdownEditor>;
</script>

<script lang="ts">
	import { page } from "$app/state";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { resolveMarkdownMentions, type MarkdownMention } from "#lib/api/markupMentions.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import { onMount, untrack, type Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import type {
		ClipboardEventHandler,
		DragEventHandler,
		KeyboardEventHandler
	} from "svelte/elements";
	import ChevronDown from "$icon/chevron-down";
	import List from "$icon/list";
	import Button from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import Kbd from "#lib/components/ui/Kbd.svelte";
	import MarkdownPreviewToggle from "#lib/components/ui/MarkdownPreviewToggle.svelte";
	import MarkdownSelectionToolbar from "#lib/components/ui/MarkdownSelectionToolbar.svelte";
	import MarkdownTypeahead from "#lib/components/ui/MarkdownTypeahead.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import {
		applyEdit,
		pasteLink,
		uploadedImages,
		type Edit,
		type Selection
	} from "#lib/components/ui/markdownFormat.ts";
	import {
		BLOCK_TOOLS,
		INLINE_TOOLS,
		LIST_TOOLS,
		SELECTION_BLOCK_TOOLS,
		SELECTION_TOOLS,
		SLASH_COMMANDS,
		type Tool
	} from "#lib/components/ui/markdownTools.ts";
	import {
		blobLink,
		loadMarkup,
		mediaUrl,
		renderPreview,
		type MarkupContext
	} from "#lib/markup/index.ts";
	import { blobCidOf, type PendingImage } from "#lib/api/markupBlobs.ts";
	import { ImageError, prepareImage } from "#lib/images.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import { codeblockToolbars } from "#lib/components/ui/codeblockToolbars.ts";
	import { mermaidDiagrams } from "#lib/components/ui/mermaidDiagrams.ts";
	import { ticketRefs } from "#lib/components/repo/tickets/ticketRefs.ts";
	import { isMac, keyLabel } from "#lib/components/ui/keyLabels.ts";

	const TOOLBAR: { label: string; tool?: Tool }[] = [
		...INLINE_TOOLS.map((tool) => ({ label: tool.label, tool })),
		{ label: "List" },
		...BLOCK_TOOLS.map((tool) => ({ label: tool.label, tool }))
	];

	const PRIORITY = [
		"Image",
		"Bold",
		"Italic",
		"Strikethrough",
		"Code",
		"Link",
		"List",
		"Code block",
		"Table",
		"Separator"
	];

	interface Props {
		value?: string;
		mentions?: MarkdownMention[];
		markup: MarkupContext;
		preview?: boolean;
		toolbar?: boolean | "selection";
		id?: string;
		name?: string;
		rows?: number;
		placeholder?: string;
		disabled?: boolean;
		autofocus?: boolean;
		transparent?: boolean;
		compact?: boolean;
		fit?: boolean;
		layered?: boolean;
		trailing?: Snippet;
		testid?: string;
		// the did that will own the record, dropping images only works where it's set
		owner?: string;
		// pending images, uploaded to owner when the record is saved
		pending?: PendingImage[];
		element?: HTMLTextAreaElement;
	}

	let {
		value = $bindable(""),
		mentions: saved = [],
		markup,
		preview = $bindable(false),
		toolbar = true,
		id,
		name,
		rows = 3,
		placeholder,
		disabled = false,
		autofocus = false,
		transparent = false,
		compact = false,
		fit = false,
		layered = false,
		trailing,
		testid,
		owner,
		pending = $bindable([]),
		element: textareaEl = $bindable()
	}: Props = $props();

	const uid = $props.id();
	const textareaId = $derived(id ?? `${uid}-textarea`);
	const listId = `${uid}-suggestions`;
	const classes = $derived(markdownEditor({ transparent, compact, layered, disabled }));

	let typeahead = $state<ReturnType<typeof MarkdownTypeahead>>();
	let selectionBar = $state<ReturnType<typeof MarkdownSelectionToolbar>>();
	let mac = $state(false);
	let listOpen = $state(false);
	let focused = $state(false);
	const toolTabindex = $derived(focused ? undefined : -1);
	let toolRow = $state<HTMLElement>();
	let moreEl = $state<HTMLElement>();
	const toolEls: Record<string, HTMLElement> = $state({});
	const toolWidths: Record<string, number> = {};
	let moreWidth = 0;
	let visibleCount = $state(PRIORITY.length);
	const shown = (label: string) => PRIORITY.indexOf(label) < visibleCount;
	const overflowed = $derived(TOOLBAR.filter((item) => !shown(item.label)));

	const fitToolbar = () => {
		const row = toolRow;
		if (!row) return;
		for (const label of PRIORITY) {
			const width = toolEls[label]?.getBoundingClientRect().width ?? 0;
			if (width > 0) toolWidths[label] = width;
		}
		const measuredMore = moreEl?.getBoundingClientRect().width ?? 0;
		if (measuredMore > 0) moreWidth = measuredMore;
		if (PRIORITY.some((label) => !toolWidths[label])) return;
		const gap = parseFloat(getComputedStyle(row).columnGap) || 0;
		const available = row.clientWidth;
		const all = PRIORITY.reduce((sum, label) => sum + toolWidths[label] + gap, -gap);
		if (all <= available) {
			visibleCount = PRIORITY.length;
			return;
		}
		const budget = available - (moreWidth || toolWidths.Bold) - gap;
		let used = -gap;
		let count = 0;
		for (const label of PRIORITY) {
			if (used + gap + toolWidths[label] > budget) break;
			used += gap + toolWidths[label];
			count++;
		}
		visibleCount = count;
	};

	$effect(() => {
		const row = toolRow;
		if (!row) return;
		const observer = new ResizeObserver(fitToolbar);
		observer.observe(row);
		return () => observer.disconnect();
	});

	onMount(() => {
		mac = isMac();
		return () => objectUrls.forEach((url) => URL.revokeObjectURL(url));
	});

	$effect(() => {
		if (autofocus) textareaEl?.focus();
	});

	$effect(() => {
		const el = textareaEl;
		if (!(compact || fit) || !el) return;
		void value;
		// a fit field only grows, so typing doesn't undo a height dragged with the resize handle
		if (compact || !value) el.style.height = "auto";
		if (el.scrollHeight > el.clientHeight) el.style.height = `${el.scrollHeight}px`;
	});

	const hasContent = $derived(value.trim() !== "");

	let knownMentions = untrack(() => saved);
	$effect(() => {
		if (value === "") knownMentions = saved;
	});

	let resolving:
		{ text: string; pending: ReturnType<typeof resolveMarkdownMentions> } | undefined;
	export const resolveMentions = () => {
		const text = value;
		if (resolving?.text === text) return resolving.pending;
		const pending = resolveBodyMentions(text).finally(() => {
			if (resolving?.pending === pending) resolving = undefined;
		});
		resolving = { text, pending };
		return pending;
	};

	const resolveBodyMentions = async (text: string) => {
		const repo = await (page.data.repo as Promise<RepoInfo> | RepoInfo | undefined);
		const url = page.data.publicConfig?.bobbinUrl as string | undefined;
		const resolved = await resolveMarkdownMentions(
			url ? createBobbinClient({ serviceUrl: url }) : undefined,
			repo?.repoDid,
			text,
			knownMentions
		);
		if (text === value) knownMentions = resolved;
		return resolved;
	};

	const render = async (text: string, ctx: MarkupContext) => {
		const mentions = await resolveMentions();
		return renderPreview(text, mentions, { ...ctx, sourceLines: true, collapseCode: true });
	};

	const rendered = $derived(preview && hasContent ? render(value, markup) : null);

	const shortcutKeys = (tool: Tool): string[] =>
		tool.key
			? [
					keyLabel("mod", mac),
					...(tool.shift ? [keyLabel("shift", mac)] : []),
					tool.key.toUpperCase()
				]
			: [];

	const ariaShortcut = (tool: Tool) =>
		tool.key
			? [
					mac ? "Meta" : "Control",
					...(tool.shift ? ["Shift"] : []),
					tool.key.toUpperCase()
				].join("+")
			: undefined;

	const apply = (format: (selection: Selection) => Edit) => {
		if (!textareaEl) return;
		const { value: text, selectionStart: start, selectionEnd: end } = textareaEl;
		applyEdit(textareaEl, format({ value: text, start, end }));
	};

	const handleKeydown: KeyboardEventHandler<HTMLTextAreaElement> = (event) => {
		if (typeahead?.keydown(event)) return;
		if (event.key === "Escape" && selectionBar?.dismiss()) {
			event.preventDefault();
			event.stopPropagation();
			return;
		}
		if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
		if (event.key === "Enter") {
			event.preventDefault();
			event.currentTarget.form?.requestSubmit();
			return;
		}
		if (mac ? event.ctrlKey : event.metaKey) return;
		const key = event.key.toLowerCase();
		const tool = INLINE_TOOLS.find((t) => t.key === key && !!t.shift === event.shiftKey);
		if (!tool) return;
		event.preventDefault();
		apply(tool.format);
	};

	const handlePaste: ClipboardEventHandler<HTMLTextAreaElement> = (event) => {
		const { value: text, selectionStart: start, selectionEnd: end } = event.currentTarget;
		const pasted = [...(event.clipboardData?.files ?? [])].filter(
			(file) => owner && file.type.startsWith("image/") && file.size > 0
		);
		if (pasted.length > 0) {
			event.preventDefault();
			void addImages(pasted);
			return;
		}
		const edit = pasteLink(
			{ value: text, start, end },
			event.clipboardData?.getData("text/plain") ?? ""
		);
		if (!edit) return;
		event.preventDefault();
		applyEdit(event.currentTarget, edit);
	};

	const objectUrls: string[] = [];
	let imageError = $state<string>();
	let fileInput = $state<HTMLInputElement>();

	const prepare = async (file: File) => {
		const prepared = await prepareImage(file);
		const cid = await blobCidOf(prepared);
		const bitmap = await createImageBitmap(prepared);
		const { width, height } = bitmap;
		bitmap.close();
		const url = URL.createObjectURL(prepared);
		objectUrls.push(url);
		return { cid, file: prepared, url, width, height };
	};

	const addImages = async (files: File[]) => {
		if (!owner) return;
		imageError = undefined;
		const results = await Promise.allSettled(files.map(prepare));
		const ready = results.flatMap((result, i) => {
			if (result.status === "fulfilled") return [result.value];
			imageError =
				result.reason instanceof ImageError
					? result.reason.message
					: `"${files[i].name}" couldn't be added.`;
			return [];
		});
		if (ready.length === 0) return;
		pending = [...pending, ...ready.map(({ cid, file, url }) => ({ cid, file, url }))];
		apply((s) =>
			uploadedImages(
				s,
				ready.map(({ cid, width, height }) => ({
					url: blobLink(owner, cid),
					width,
					height
				}))
			)
		);
	};

	export const pickImages = () => fileInput?.click();

	const activate = (tool: Tool) => {
		if (tool.pick && owner) pickImages();
		else apply(tool.format);
	};

	const handleFiles = (event: Event & { currentTarget: HTMLInputElement }) => {
		const files = [...(event.currentTarget.files ?? [])];
		event.currentTarget.value = "";
		void addImages(files);
	};

	// a dropped image isn't served until a saved record references it, so preview shows the local copy
	const localImages =
		(html: string | null): Attachment<HTMLElement> =>
		(node) => {
			if (!owner || !html) return;
			for (const image of pending) {
				const src = mediaUrl(blobLink(owner, image.cid), markup);
				for (const img of node.querySelectorAll("img"))
					if (img.getAttribute("src") === src) img.src = image.url;
			}
		};

	const handleDragover: DragEventHandler<HTMLTextAreaElement> = (event) => {
		if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
	};

	const handleDrop: DragEventHandler<HTMLTextAreaElement> = (event) => {
		const images = [...(event.dataTransfer?.files ?? [])].filter(
			(file) => file.type.startsWith("image/") && file.size > 0
		);
		if (images.length === 0) return;
		event.preventDefault();
		void addImages(images);
	};

	$effect.pre(() => {
		if (preview) untrack(() => typeahead?.close());
	});

	const handleKeyup = (event: KeyboardEvent) => {
		if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) typeahead?.refresh();
	};
</script>

{#snippet listItems()}
	{#each LIST_TOOLS as tool (tool.label)}
		<DropdownItem icon={tool.icon} onclick={() => apply(tool.format)}>
			{tool.label}
		</DropdownItem>
	{/each}
{/snippet}

{#snippet toolButton(tool: Tool, tabindex?: number)}
	{@const keys = shortcutKeys(tool)}
	<Tooltip bubbleClass={keys.length > 0 ? "pt-1" : undefined}>
		{#snippet content()}
			<span class="flex items-center gap-xs">
				{tool.label}
				{#if keys.length > 0}
					<span class="flex items-center gap-3xs">
						{#each keys as key (key)}
							<Kbd inverted>{key}</Kbd>
						{/each}
					</span>
				{/if}
			</span>
		{/snippet}
		<Button
			variant="ghost"
			size="mini"
			icon={tool.icon}
			aria-label={tool.label}
			aria-keyshortcuts={ariaShortcut(tool)}
			disabled={disabled || preview}
			{tabindex}
			onclick={() => activate(tool)}
			class="hit-area-x-1.5 overflow-visible"
		/>
	</Tooltip>
{/snippet}

<div
	class={classes.root()}
	onfocusin={() => (focused = true)}
	onfocusout={(event) => {
		if (!event.currentTarget.contains(event.relatedTarget as Node | null)) focused = false;
	}}
>
	{#if !compact && toolbar === true}
		<div class={classes.toolbar()}>
			<div
				bind:this={toolRow}
				role="toolbar"
				aria-label="Formatting"
				aria-controls={textareaId}
				class="flex min-w-0 flex-1 items-center gap-xs overflow-x-clip [overflow-clip-margin:var(--spacing-2xs)]"
			>
				{#each TOOLBAR as item (item.label)}
					<div
						bind:this={toolEls[item.label]}
						class={shown(item.label) ? "flex" : "hidden"}
					>
						{#if item.tool}
							{@render toolButton(item.tool, toolTabindex)}
						{:else}
							<Tooltip content="List" disabled={listOpen}>
								<Dropdown
									variant="button"
									buttonVariant="ghost"
									size="mini"
									label="List"
									disabled={disabled || preview}
									tabindex={toolTabindex}
									onOpenChange={(open) => (listOpen = open)}
								>
									{#snippet trigger()}
										<List class="size-3 shrink-0" aria-hidden="true" />
										<ChevronDown class="size-3 shrink-0" aria-hidden="true" />
									{/snippet}
									{@render listItems()}
								</Dropdown>
							</Tooltip>
						{/if}
					</div>
				{/each}
				{#if overflowed.length > 0}
					<div bind:this={moreEl} class="flex">
						<MoreMenu
							label="More formatting"
							size="mini"
							align="left"
							disabled={disabled || preview}
							tabindex={toolTabindex}
						>
							{#each overflowed as item (item.label)}
								{#if item.tool}
									{@const tool = item.tool}
									<DropdownItem icon={tool.icon} onclick={() => activate(tool)}>
										{tool.label}
									</DropdownItem>
								{:else}
									{@render listItems()}
								{/if}
							{/each}
						</MoreMenu>
					</div>
				{/if}
			</div>
			<div class="px-xs">
				<MarkdownPreviewToggle
					bind:checked={preview}
					disabled={disabled || (!preview && !hasContent)}
					tabindex={toolTabindex}
				/>
			</div>
		</div>
	{/if}
	<div class={classes.body()}>
		<Textarea
			id={textareaId}
			data-testid={testid}
			{name}
			rows={compact || fit ? 1 : rows}
			size={compact || fit ? "unsized" : "regular"}
			resizeable={!compact}
			{placeholder}
			bind:value
			bind:element={textareaEl}
			{disabled}
			aria-autocomplete="list"
			aria-controls={listId}
			aria-activedescendant={typeahead?.activeDescendant()}
			onkeydown={handleKeydown}
			onkeyup={handleKeyup}
			onpaste={handlePaste}
			ondragover={owner ? handleDragover : undefined}
			ondrop={owner ? handleDrop : undefined}
			oninput={() => typeahead?.refresh()}
			onclick={() => typeahead?.refresh()}
			onscroll={() => typeahead?.refresh()}
			onfocus={() => void loadMarkup().catch(() => {})}
			onblur={() => typeahead?.close()}
			class={classes.field()}
		/>
		{#if toolbar === "selection"}
			<MarkdownSelectionToolbar
				bind:this={selectionBar}
				textarea={textareaEl}
				disabled={disabled || preview}
			>
				{#each SELECTION_TOOLS as tool (tool.label)}
					{@render toolButton(tool)}
				{/each}
				<div role="separator" class="mx-3xs h-4 w-px bg-border-default"></div>
				{#each SELECTION_BLOCK_TOOLS as tool (tool.label)}
					{@render toolButton(tool)}
				{/each}
			</MarkdownSelectionToolbar>
		{/if}
		{#if trailing}
			<div class="shrink-0">
				{@render trailing()}
			</div>
		{/if}
		{#if preview}
			<div class="relative col-start-1 row-start-1 flex flex-col">
				<Pending>
					{#snippet failed()}
						<div
							class="px-2.5 py-xs typography-paragraph-small text-foreground-subtle italic"
							data-preview-ready
						>
							Could not render preview.
						</div>
					{/snippet}
					{@const html = await rendered}
					<div
						class="markup px-2.5 py-xs"
						data-preview-ready
						use:codeblockToolbars={html}
						use:mermaidDiagrams={html}
						use:ticketRefs={html}
						{@attach localImages(html)}
					>
						<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
						{@html html}
					</div>
				</Pending>
			</div>
		{/if}
	</div>
</div>

{#if owner}
	<input
		type="file"
		accept="image/*"
		multiple
		hidden
		bind:this={fileInput}
		onchange={handleFiles}
	/>
	<ErrorAlert label={imageError} class="mt-xs" />
{/if}

<MarkdownTypeahead
	bind:this={typeahead}
	textarea={textareaEl}
	{listId}
	commands={toolbar === "selection" ? SLASH_COMMANDS : undefined}
	oncommand={activate}
/>
