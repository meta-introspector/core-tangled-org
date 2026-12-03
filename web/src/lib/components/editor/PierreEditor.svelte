<script lang="ts">
	import { untrack } from "svelte";
	import { browser } from "$app/env";
	import { File } from "@pierre/diffs";
	import { Editor, type EditorChangeEvent } from "@pierre/diffs/edit";
	import { clearPierreRender, pierreFileOptions } from "#lib/components/repo/pierre.ts";
	import editorCSS from "#lib/components/editor/pierreEditor.css?inline";

	interface Props {
		name?: string;
		contents?: string;
		wrap?: boolean;
		disabled?: boolean;
		onchange?: (contents: string) => void;
		class?: string;
	}

	let {
		name = "snippet.txt",
		contents = $bindable(""),
		wrap = false,
		disabled = false,
		onchange,
		class: className = ""
	}: Props = $props();

	let element: HTMLElement | undefined = $state();
	let instance: File<undefined, undefined> | undefined;
	let editor: Editor<"file", undefined, undefined> | undefined;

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
			{ ...pierreFileOptions(initialWrap), unsafeCSS: editorCSS },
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
			onChange: (event: EditorChangeEvent<"file", undefined, undefined>) => {
				const text = event.file.contents ?? "";
				contents = text;
				onchange?.(text);
			}
		});
		const detach = ed.edit(created);
		editor = ed;

		return () => {
			detach();
			ed.cleanUp();
			created.cleanUp();
			editor = undefined;
			instance = undefined;
		};
	});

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

<div
	class={[
		"relative w-full overflow-clip rounded-md border border-border-default bg-background-default transition-colors",
		"focus-within:border-border-focus focus-within:ring-1 focus-within:ring-border-focus",
		disabled && "pointer-events-none opacity-60",
		className
	]}
>
	<diffs-container
		bind:this={element}
		role="presentation"
		onmousedown={focusEndBelowText}
		class="diffs-container block max-h-175 min-h-90 overflow-auto"
	></diffs-container>
</div>

<style>
	/* iOS zooms into editable text under 16px; the scoped selector outranks pierre.css */
	@media (pointer: coarse) {
		:global(:root) diffs-container {
			--diffs-font-size: 1rem;
		}
	}
</style>
