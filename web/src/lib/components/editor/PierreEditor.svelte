<script lang="ts">
	import { onDestroy, onMount, untrack, type Snippet } from "svelte";
	import { browser } from "$app/env";
	import { File } from "@pierre/diffs";
	import { Editor, type EditorChangeEvent } from "@pierre/diffs/edit";
	import { clearPierreRender, pierreFileOptions } from "#lib/components/repo/pierre.ts";
	import ColorPicker from "#lib/components/editor/ColorPicker.svelte";
	import {
		readRecentColors,
		rememberColor,
		sameColor,
		saveRecentColors
	} from "#lib/components/editor/pickerColor.ts";
	import { watchSwatches, type SwatchLayout } from "#lib/components/editor/swatchLayout.ts";
	import SwatchRow from "#lib/components/editor/SwatchRow.svelte";
	import type { ColorToken } from "#lib/components/editor/cssSwatches.ts";

	interface Props {
		name?: string;
		contents?: string;
		wrap?: boolean;
		colorSwatches?: (css: string) => ColorToken[];
		skeleton?: Snippet;
		disabled?: boolean;
		onchange?: (contents: string) => void;
		oncaret?: (offset: number | undefined) => void;
		oncolorpreview?: (css: string | undefined) => void;
		class?: string;
	}

	let {
		name = "snippet.txt",
		contents = $bindable(""),
		wrap = false,
		colorSwatches,
		skeleton,
		disabled = false,
		onchange,
		oncaret,
		oncolorpreview,
		class: className = ""
	}: Props = $props();

	let element: HTMLElement | undefined = $state();
	let attached = $state(false);
	let instance: File<undefined, undefined> | undefined;
	let editor: Editor<"file", undefined, undefined> | undefined;
	let layout = $state.raw<SwatchLayout>({ rows: [], inline: [], columns: 0, gutter: 0 });

	$effect(() => {
		if (!browser) return;
		const host = element;
		if (!host) return;

		clearPierreRender(host);
		const initialName = untrack(() => name);
		const initialContents = untrack(() => contents);
		const initialWrap = untrack(() => wrap);

		// pierre hands its re-renders (a finished highlight) to the owner; it renders
		// itself while an edit session is attached
		const created: File<undefined, undefined> = new File<undefined, undefined>(
			pierreFileOptions(initialWrap),
			undefined,
			() =>
				created.render({
					file: {
						name: untrack(() => name),
						contents: editor?.getText() ?? untrack(() => contents)
					},
					forceRender: true
				})
		);

		created.hydrate({
			file: { name: initialName, contents: initialContents },
			fileContainer: host
		});
		instance = created;

		const ed = new Editor<"file", undefined, undefined>("file", {
			onAttach: () => (attached = true),
			onChange: (event: EditorChangeEvent<"file", undefined, undefined>) => {
				const text = event.file.contents ?? "";
				contents = text;
				onchange?.(text);
			}
		});
		const detach = ed.edit(created);
		editor = ed;
		$effect(() => {
			if (!colorSwatches || !host.shadowRoot) return;
			const colors = colorSwatches;
			const watcher = watchSwatches(host, ed, (next) => (layout = next));
			$effect(() => watcher.show(colors(contents)));
			return watcher.stop;
		});

		return () => {
			detach();
			ed.cleanUp();
			created.cleanUp();
			attached = false;
			editor = undefined;
			instance = undefined;
		};
	});

	$effect(() => {
		const host = element;
		const report = oncaret;
		if (!report || !host) return;
		const update = () => {
			const selection = editor?.getViewState().selections?.at(-1);
			const pos = selection?.direction === -1 ? selection.start : selection?.end;
			report(
				pos && host.shadowRoot?.activeElement?.matches("[contenteditable=true]")
					? editor?.getEditState()?.document.offsetAt(pos)
					: undefined
			);
		};
		let frame = 0;
		const schedule = () => {
			if (!frame)
				frame = requestAnimationFrame(() => {
					frame = 0;
					update();
				});
		};
		const listeners = new AbortController();
		for (const name of ["focusin", "focusout", "keyup", "pointerup"])
			host.addEventListener(name, schedule, { signal: listeners.signal });
		document.addEventListener("selectionchange", schedule, { signal: listeners.signal });
		return () => {
			cancelAnimationFrame(frame);
			listeners.abort();
			report(undefined);
		};
	});

	export function jumpTo(offset: number, append = "") {
		const doc = editor?.getEditState()?.document;
		if (!editor || !doc || disabled) return;
		if (append) {
			const end = doc.positionAt(editor.getText().length);
			editor.applyEdits([{ range: { start: end, end }, newText: append }]);
		}
		const { line, character } = doc.positionAt(offset);
		editor.focus({ lineNumber: line + 1, character });
	}

	function revealSwatch(event: FocusEvent & { currentTarget: HTMLButtonElement }) {
		const code = element?.shadowRoot?.querySelector<HTMLElement>("[data-code]");
		if (!code) return;
		const rect = event.currentTarget.getBoundingClientRect();
		const box = code.getBoundingClientRect();
		const zoom = code.currentCSSZoom || 1;
		const left = box.left + layout.gutter * zoom;
		if (rect.left < left) code.scrollLeft += (rect.left - left) / zoom;
		else if (rect.right > box.right) code.scrollLeft += (rect.right - box.right) / zoom;
	}

	const panelId = $props.id();
	let panel = $state<HTMLElement>();
	let choice = $state<{ token: ColorToken; source: string; value: string }>();
	let recent = $state.raw<string[]>([]);
	onMount(() => {
		if (colorSwatches) recent = readRecentColors();
	});

	function pick(token: ColorToken) {
		if (choice && panel?.matches(":popover-open")) {
			const { source, token: previous } = choice;
			panel.hidePopover();
			if (previous.offset < token.offset)
				token = { ...token, offset: token.offset + (contents.length - source.length) };
		}
		choice = { token, source: contents, value: token.hex };
	}

	// a click in the preview iframe doesn’t dismiss the parent popover
	$effect(() => {
		if (!choice || !panel) return;
		const dismiss = () => panel?.hidePopover();
		window.addEventListener("blur", dismiss);
		return () => window.removeEventListener("blur", dismiss);
	});

	onDestroy(() => oncolorpreview?.(undefined));

	function previewColor(hex: string) {
		if (!choice || choice.source !== contents) return;
		const { token, source } = choice;
		choice.value = hex;
		oncolorpreview?.(
			sameColor(hex, token.hex)
				? source
				: source.slice(0, token.offset) +
						hex +
						source.slice(token.offset + token.source.length)
		);
	}

	function finishColor() {
		oncolorpreview?.(undefined);
		const doc = editor?.getEditState()?.document;
		if (!choice || !editor || !doc || disabled || editor.getText() !== choice.source) return;
		const { value, token } = choice;
		const { offset, hex, source } = token;
		if (sameColor(value, hex) || doc.getTextSlice(offset, offset + source.length) !== source)
			return;
		editor.applyEdits([
			{
				range: {
					start: doc.positionAt(offset),
					end: doc.positionAt(offset + source.length)
				},
				newText: value
			}
		]);
		recent = rememberColor(value, recent);
		saveRecentColors(recent);
	}

	function closeFromField() {
		const pos = choice && editor?.getEditState()?.document.positionAt(choice.token.offset);
		panel?.hidePopover();
		if (pos)
			editor?.focus({
				lineNumber: pos.line + 1,
				character: pos.character,
				preventScroll: true
			});
	}

	const focusEndBelowText = (event: MouseEvent) => {
		if (event.button !== 0 || !editor || !element) return;
		const editable = element.shadowRoot?.querySelector("[contenteditable='true']");
		if (!editable || event.clientY <= editable.getBoundingClientRect().bottom) return;
		event.preventDefault();
		const lines = editor.getText().split("\n");
		editor.focus({ lineNumber: lines.length, character: lines.at(-1)?.length ?? 0 });
	};

	let lastName: string | undefined;
	$effect(() => {
		const targetName = name;
		if (lastName === undefined) {
			lastName = targetName;
			return;
		}
		if (targetName !== lastName) {
			lastName = targetName;
			const timer = setTimeout(() => {
				if (instance && editor) {
					const currentText = editor.getText();
					instance.render({
						file: { name: targetName, contents: currentText },
						forceRender: true
					});
				}
			}, 150);
			return () => clearTimeout(timer);
		}
	});
</script>

{#snippet swatch(token: ColorToken, line: number, inline = false)}
	<button
		type="button"
		class={[
			"block shrink-0 cursor-pointer rounded-sm border border-border-default focus-visible:outline-2 focus-visible:outline-border-focus",
			inline ? "size-3.5" : "size-4"
		]}
		style:background-color={token.offset === choice?.token.offset ? choice.value : token.hex}
		aria-label={`Edit ${token.source} on line ${line + 1}`}
		title={token.source === token.hex ? undefined : `${token.source}: ${token.hex}`}
		aria-haspopup="dialog"
		popovertarget={panelId}
		popovertargetaction="show"
		{disabled}
		onfocus={inline ? revealSwatch : undefined}
		onclick={() => pick(token)}
	></button>
{/snippet}

<div
	aria-busy={skeleton && !attached ? true : undefined}
	class={[
		"relative grid max-h-175 w-full grid-cols-[auto_minmax(0,1fr)] grid-rows-[minmax(max-content,1fr)] overflow-auto rounded-md border border-border-default bg-background-default transition-colors",
		"focus-within:border-border-focus focus-within:ring-1 focus-within:ring-border-focus",
		disabled && "pointer-events-none opacity-60",
		className
	]}
>
	{#if colorSwatches}
		<div
			class="relative bg-background-subtle"
			style:width={layout.columns ? `${layout.columns * 1.25 + 0.375}rem` : "0"}
		>
			{#each layout.rows as row (row.line)}
				<SwatchRow {...row} {swatch} />
			{/each}
		</div>
		<div
			class="pointer-events-none relative z-1 col-start-2 row-start-1 overflow-clip"
			style:clip-path={`inset(0 0 0 ${layout.gutter}px)`}
		>
			{#each layout.inline as { token, line, center, right }, i (i)}
				<div
					class="pointer-events-auto absolute -translate-x-[calc(100%+0.25rem)] -translate-y-1/2"
					style:top={`${center}px`}
					style:left={`${right}px`}
				>
					{@render swatch(token, line, true)}
				</div>
			{/each}
		</div>
	{/if}
	<diffs-container
		bind:this={element}
		role="presentation"
		onmousedown={focusEndBelowText}
		class="diffs-container col-start-2 row-start-1 block min-h-90"
	></diffs-container>
	{#if skeleton && !attached}
		<div
			class="pointer-events-none absolute inset-0 z-10 overflow-clip rounded-[inherit] bg-background-default"
			aria-hidden="true"
		>
			{@render skeleton()}
		</div>
	{/if}
</div>

{#if colorSwatches}
	<div
		bind:this={panel}
		id={panelId}
		popover="auto"
		role="dialog"
		aria-label="Edit color"
		tabindex="-1"
		class="swatch-picker m-auto max-h-[calc(100dvh-1rem)] w-60 max-w-[calc(100vw-1rem)] overflow-auto rounded-md bg-background-default p-sm text-foreground-default shadow-regular edge-ring focus:outline-none"
		onbeforetoggle={(event) => {
			if (event.newState === "closed") finishColor();
		}}
		ontoggle={(event) => {
			if (event.newState === "open") panel?.focus({ preventScroll: true });
			else choice = undefined;
		}}
	>
		{#if choice}
			{#key choice}
				{#if !choice.token.source.startsWith("#")}
					<p class="mb-xs typography-paragraph-small text-foreground-muted">
						Picking a different color replaces <code class="break-all"
							>{choice.token.source}</code
						> here.
					</p>
				{/if}
				<ColorPicker
					hex={choice.token.hex}
					onpreview={previewColor}
					{recent}
					onclose={closeFromField}
				/>
			{/key}
		{/if}
	</div>
{/if}

<style>
	@supports (position-area: bottom) and (position-try: flip-block) {
		.swatch-picker {
			position: absolute;
			inset: auto;
			margin: 0.25rem 0;
			position-area: block-end span-inline-end;
			position-try-fallbacks:
				flip-block,
				flip-inline,
				flip-block flip-inline;
		}
	}

	/* iOS zooms into editable text under 16px; the scoped selector outranks pierre.css */
	@media (pointer: coarse) {
		:global(:root) diffs-container {
			--diffs-font-size: 1rem;
		}
	}
</style>
