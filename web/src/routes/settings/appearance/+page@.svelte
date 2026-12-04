<script lang="ts">
	import { onMount, tick } from "svelte";
	import { browser } from "$app/env";
	import ChevronDown from "$icon/chevron-down";
	import SquareMousePointer from "$icon/square-mouse-pointer";
	import Sun from "$icon/sun";
	import Moon from "$icon/moon";
	import PaintRoller from "$icon/paint-roller";
	import UndoIcon from "$icon/undo-2";
	import { resolve } from "$app/paths";
	import { parseThemeCSS } from "#lib/components/editor/parseThemeCSS.ts";
	import { resolveColors } from "#routes/settings/appearance/resolveColors.ts";
	import {
		colorSources,
		literalSwatches,
		type ColorToken
	} from "#lib/components/editor/cssSwatches.ts";
	import editorSkeleton from "#lib/bones/editor-pierreeditor--skeleton-fixture.bones.json";
	import Bones from "#lib/components/ui/Bones.svelte";
	import PierreEditor from "#lib/components/editor/PierreEditor.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { THEME_FILENAME } from "#lib/components/strings/themeString.ts";
	import Button, { buttonIcon, buttonPressedClass } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Link from "#lib/components/ui/Link.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ResizeHandle from "#lib/components/ui/ResizeHandle.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import Select from "#lib/components/ui/Select.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { validateCSS } from "#lib/customTheme.ts";
	import {
		readInstalledTheme,
		restoreRemovedTheme,
		revokeThemeResources,
		saveTheme,
		watchThemeStorage
	} from "#lib/customThemeClient.ts";
	import type { RuleTarget } from "#routes/settings/appearance/inspectTarget.ts";
	import { hookRule, selectorAt, themeRules } from "#routes/settings/appearance/hookRule.ts";
	import type { PreviewPage } from "#routes/settings/appearance/previewPages.ts";
	import PreviewBrowser from "#routes/settings/appearance/PreviewBrowser.svelte";
	import ThemePreview from "#routes/settings/appearance/ThemePreview.svelte";
	import ThemeStrings from "#routes/settings/appearance/ThemeStrings.svelte";
	import { draftAppearance, starters, template } from "#routes/settings/appearance/starters.ts";

	type Appearance = "light" | "dark";
	type Draft = {
		css: string;
		baseline: string;
		mode: Appearance;
		allowExternal: boolean;
		installedSource: string | undefined;
	};
	type DraftAction = {
		title: string;
		description: string;
		label: string;
		run: () => void;
	};

	const installed = browser ? readInstalledTheme() : null;
	const initialDraft = installed?.css ?? template;
	let draft = $state(initialDraft);
	let baseline = $state(initialDraft);
	const dirty = $derived(draft !== baseline);
	let installedSource = installed?.css;
	let allowExternal = $state(false);
	let confirmExternal = $state(false);
	let confirmDraft = $state(false);
	let draftAction = $state.raw<DraftAction>();
	let undo = $state.raw<{ draft: Draft; removed?: NonNullable<typeof installed> }>();
	const selectedStarter = $derived(starters.find(({ css }) => css === draft));
	let mode = $state<Appearance>("light");
	const nextMode = $derived(mode === "light" ? "dark" : "light");
	const previewModeLabel = $derived(nextMode === "light" ? "Preview light" : "Preview dark");
	let revision = $state(0);
	let editor = $state<ReturnType<typeof PierreEditor>>();
	let inspect = $state(false);
	let pane = $state<"code" | "preview">("code");
	const editorPane = $props.id();
	let workspace = $state<DOMRectReadOnly>();
	let splitGutter = $state(0);
	let resizing = $state(false);
	const minimumEditorWidth = 352;
	const minimumPreviewWidth = 320;
	const defaultEditorShare = 0.4;
	let editorShare = $state(defaultEditorShare);
	const splitWidth = $derived(Math.max(0, (workspace?.width ?? 0) - splitGutter));
	const maximumEditorWidth = $derived(
		Math.max(minimumEditorWidth, Math.floor(splitWidth - minimumPreviewWidth))
	);
	const widthFor = (share: number) =>
		Math.min(maximumEditorWidth, Math.max(minimumEditorWidth, Math.round(splitWidth * share)));
	const editorWidth = $derived(widthFor(editorShare));
	const defaultEditorWidth = $derived(widthFor(defaultEditorShare));
	function setEditorWidth(width: number) {
		if (splitWidth > 0)
			editorShare = width === defaultEditorWidth ? defaultEditorShare : width / splitWidth;
	}

	let scene = $state<PreviewPage>("pull");
	let caret = $state<number>();
	const sheet = $derived(parseThemeCSS(draft));
	const sources = $derived(colorSources(draft, sheet));
	const rules = $derived(themeRules(draft, sheet));
	const activeSelector = $derived(selectorAt(rules, caret));
	let notice = $state("");
	let failure = $state("");
	let lastValid = $state("");
	let colorPreview = $state<string>();
	let sampled = $state.raw<{ source: string; tokens: ColorToken[] }>();
	const siteMode = () => (document.documentElement.classList.contains("dark") ? "dark" : "light");
	const previewSource = $derived(colorPreview ?? draft);
	const appliedNotice = "Theme applied in this browser.";

	const invalid = $derived.by(() => {
		try {
			validateCSS(previewSource, allowExternal);
			return "";
		} catch (error) {
			return error instanceof Error ? error.message : "Check the draft for invalid CSS.";
		}
	});
	const preview = $derived(invalid ? lastValid : previewSource);
	$effect(() => {
		if (!invalid) lastValid = previewSource;
	});

	onMount(() => {
		mode = draftAppearance(sheet) ?? siteMode();
		const params = new URL(location.href).searchParams;
		if (
			installedSource !== undefined &&
			!params.has("string") &&
			params.get("notheme") !== "1"
		) {
			allowExternal = installed?.allowExternal === true;
		}
		return watchThemeStorage(() => {
			if (!allowExternal || installedSource === undefined) return;
			const saved = readInstalledTheme();
			if (!saved?.allowExternal || saved.css !== installedSource) blockExternal();
		});
	});

	function editorColors() {
		return sampled?.source === draft ? sampled.tokens : literalSwatches(sources);
	}

	function samplePreview(source: string, doc: Document) {
		if (colorPreview === undefined && source === draft)
			sampled = { source, tokens: resolveColors(doc, sources) };
	}

	function edit(css: string) {
		colorPreview = undefined;
		draft = css;
		notice = "";
		failure = "";
	}

	function blockExternal() {
		confirmExternal = false;
		if (allowExternal) {
			try {
				lastValid = validateCSS(previewSource);
			} catch {
				lastValid = "";
			}
		}
		allowExternal = false;
	}

	function snapshot(): Draft {
		return { css: draft, baseline, mode, allowExternal, installedSource };
	}

	function changeDraft(css: string, appearance: Appearance, message: string) {
		blockExternal();
		if (css !== draft) lastValid = "";
		installedSource = undefined;
		baseline = css;
		mode = appearance;
		edit(css);
		revision++;
		notice = message;
	}

	function confirmChange(action: DraftAction) {
		draftAction = action;
		confirmDraft = true;
	}

	function requestReplacement(
		css: string,
		appearance: Appearance,
		label: string,
		message: string
	) {
		const run = () => {
			if (css !== draft) undo = { draft: snapshot() };
			changeDraft(css, appearance, message);
		};
		if (dirty && css !== draft) {
			confirmChange({
				title: "Replace your theme draft?",
				description: "This will replace your edits. You can undo this.",
				label,
				run
			});
		} else run();
	}

	function selectStarter(value: string) {
		const starter = starters.find((item) => item.value === value);
		if (!starter) return;
		const appearance = "mode" in starter ? starter.mode : mode;
		if (starter.css === draft) {
			mode = appearance;
			return;
		}
		requestReplacement(starter.css, appearance, "Load starter", `${starter.label} loaded.`);
	}

	function importDraft(css: string) {
		requestReplacement(
			css,
			draftAppearance(parseThemeCSS(css)) ?? mode,
			"Load theme",
			"Theme loaded."
		);
	}

	function resetTheme() {
		const installedTheme = readInstalledTheme();
		if (!installedTheme && draft === template) return;
		const reset = () => {
			try {
				const previous = snapshot();
				const removed = readInstalledTheme();
				if (
					removed?.css !== installedTheme?.css ||
					removed?.allowExternal !== installedTheme?.allowExternal
				)
					throw new Error(
						"The applied theme changed in another tab. Try resetting again."
					);
				saveTheme(null);
				undo = { draft: previous, removed: removed ?? undefined };
				changeDraft(template, mode, removed ? "Custom CSS removed." : "Draft reset.");
			} catch (error) {
				failure = error instanceof Error ? error.message : "Could not reset this theme.";
			}
		};
		if (dirty || installedTheme) {
			confirmChange({
				title: "Reset custom CSS?",
				description: installedTheme
					? "This will load the template and remove the applied theme from this browser. You can undo this."
					: "This will replace your draft with the template. You can undo this.",
				label: "Reset custom CSS",
				run: reset
			});
		} else reset();
	}

	function undoChange() {
		const previous = undo;
		if (!previous) return;
		const restore = () => {
			try {
				const restored = !previous.removed || restoreRemovedTheme(previous.removed);
				const old = previous.draft;
				let message = "Previous draft restored.";
				if (previous.removed) {
					message = restored
						? "Draft and applied theme restored."
						: "Previous draft restored. The applied theme changed in another tab.";
				}
				changeDraft(old.css, old.mode, message);
				baseline = old.baseline;
				installedSource = old.installedSource;
				const saved = readInstalledTheme();
				allowExternal =
					old.allowExternal &&
					(installedSource === undefined ||
						(saved?.css === installedSource && saved.allowExternal));
				undo = undefined;
			} catch (error) {
				failure =
					error instanceof Error
						? error.message
						: "Could not restore the previous draft.";
			}
		};
		if (dirty) {
			confirmChange({
				title: "Restore the previous draft?",
				description: "Restoring the previous draft will discard your latest edits.",
				label: "Restore draft",
				run: restore
			});
		} else restore();
	}

	async function inspectHook(target: RuleTarget, style: CSSStyleDeclaration) {
		const { offset, append } = hookRule(draft, rules, target, mode, style);
		pane = "code";
		await tick();
		editor?.jumpTo(offset, append);
	}

	function externalResources() {
		if (!allowExternal) {
			confirmExternal = true;
			return;
		}
		blockExternal();
		try {
			if (installedSource !== undefined) revokeThemeResources(installedSource);
		} catch (error) {
			failure =
				error instanceof Error ? error.message : "Could not turn off external resources.";
		}
	}

	function applyDraft() {
		try {
			saveTheme(draft, allowExternal);
			installedSource = draft;
			baseline = draft;
			if (undo?.removed) undo = { draft: undo.draft };
			failure = "";
			const appearance = draftAppearance(sheet);
			if (new URL(location.href).searchParams.get("notheme") === "1")
				notice = "Theme saved. Custom CSS is off for this page.";
			else if (appearance && appearance !== siteMode())
				notice =
					appearance === "dark"
						? "Theme saved for dark mode. Switch Tangled to dark mode to use it."
						: "Theme saved for light mode. Switch Tangled to light mode to use it.";
			else notice = appliedNotice;
		} catch (error) {
			notice = "";
			failure =
				error instanceof Error ? error.message : "Could not apply the theme. Try again.";
		}
	}
</script>

<Meta title="Appearance" noindex />

{#snippet title(className?: string)}
	<h1 class={["flex shrink-0 items-center gap-xs typography-heading-4", className]}>
		<PaintRoller class="size-5 shrink-0" aria-hidden="true" />
		Appearance
	</h1>
{/snippet}

<div
	data-fill-viewport
	data-flush-bottom
	bind:contentRect={workspace}
	style:--editor-width={splitWidth ? `${editorWidth}px` : undefined}
	class:select-none={resizing}
	class="grid min-h-0 w-full flex-1 grid-rows-[auto_auto_minmax(0,1fr)_auto] gap-y-sm px-md py-sm lg:grid-cols-[var(--editor-width,minmax(22rem,2fr))_var(--spacing-md)_minmax(0,3fr)] lg:grid-rows-[auto_minmax(0,1fr)_auto] lg:px-xl"
>
	<header class="flex items-center justify-between gap-sm lg:hidden">
		{@render title()}
		<SegmentedControl label="Theme workspace" bind:value={pane}>
			<Segment value="code">Code</Segment>
			<Segment value="preview">Preview</Segment>
		</SegmentedControl>
	</header>
	<header class="@container/editor-toolbar min-w-0 lg:col-start-1 lg:row-start-1">
		<div class="flex min-h-9 items-center gap-md">
			{@render title("max-lg:hidden")}
			<div class="flex min-w-0 flex-1 items-center gap-xs">
				<Select
					rich
					class="w-52 min-w-0"
					align="left"
					label="Starter themes"
					placeholder="Choose a starter"
					options={starters}
					bind:value={() => selectedStarter?.value ?? "", () => {}}
					onSelect={selectStarter}
				/>
				<Button
					icon={nextMode === "light" ? Sun : Moon}
					class="ms-auto shrink-0 lg:@max-[35rem]/editor-toolbar:w-8 lg:@max-[35rem]/editor-toolbar:p-0 max-lg:@max-[27rem]/editor-toolbar:w-8 max-lg:@max-[27rem]/editor-toolbar:p-0"
					onclick={() => (mode = nextMode)}
				>
					<span
						class="lg:@max-[35rem]/editor-toolbar:sr-only max-lg:@max-[27rem]/editor-toolbar:sr-only"
						>{previewModeLabel}</span
					>
				</Button>
				<Tooltip
					content="Select a preview element to edit its CSS."
					delay={500}
					skipPointerDelay={false}
					class="shrink-0"
				>
					<Button
						icon={SquareMousePointer}
						aria-pressed={inspect}
						class={`lg:@max-[25rem]/editor-toolbar:w-8 lg:@max-[25rem]/editor-toolbar:p-0 ${inspect ? buttonPressedClass : ""}`}
						onclick={() => (inspect = !inspect)}
					>
						<span class="lg:@max-[25rem]/editor-toolbar:sr-only">Inspect</span>
					</Button>
				</Tooltip>
			</div>
		</div>
	</header>
	<section
		id={editorPane}
		class={[
			"flex min-h-0 min-w-0 flex-col gap-sm lg:col-start-1 lg:row-start-2",
			pane !== "code" && "max-lg:hidden"
		]}
	>
		{#key revision}
			<PierreEditor
				bind:this={editor}
				oncaret={(offset) => (caret = offset)}
				oncolorpreview={(css) => (colorPreview = css)}
				name={THEME_FILENAME}
				bind:contents={() => draft, edit}
				colorSwatches={editorColors}
				class="max-h-full! min-h-0 flex-1"
			>
				{#snippet skeleton()}<Bones
						capture={editorSkeleton}
						intrinsicWidth
						class="[--color-background-muted:color-mix(in_srgb,var(--color-foreground-default)_18%,var(--color-background-default))]"
					/>{/snippet}
			</PierreEditor>
		{/key}
		{#if invalid}<ErrorAlert label={invalid} />{/if}
	</section>
	<div
		class="hidden justify-center lg:col-start-2 lg:row-span-3 lg:row-start-1 lg:flex"
		bind:clientWidth={splitGutter}
	>
		<ResizeHandle
			bind:width={() => editorWidth, setEditorWidth}
			bind:resizing
			min={minimumEditorWidth}
			max={maximumEditorWidth}
			resetTo={defaultEditorWidth}
			side="before"
			aria-label="Resize editor and preview"
			aria-controls={editorPane}
		/>
	</div>
	<section
		aria-label="Live preview"
		class={[
			"flex min-h-0 min-w-0 flex-col lg:col-start-3 lg:row-span-3 lg:row-start-1",
			pane !== "preview" && "max-lg:hidden",
			resizing && "pointer-events-none"
		]}
	>
		<PreviewBrowser bind:view={scene}>
			{#if invalid}
				<p
					role="status"
					class="shrink-0 border-b border-border-default bg-background-default px-sm py-xs typography-paragraph-small text-foreground-muted"
				>
					{lastValid ? "Showing the last valid CSS." : "Showing the base theme."}
				</p>
			{/if}
			<ThemePreview
				{allowExternal}
				view={scene}
				onnavigate={(view) => (scene = view)}
				css={preview}
				onsample={samplePreview}
				{mode}
				{inspect}
				{activeSelector}
				oninspect={inspectHook}
			/>
		</PreviewBrowser>
	</section>
	<footer
		class="@container/theme-actions flex min-w-0 items-center justify-between gap-sm lg:col-start-1 lg:row-start-3"
	>
		<div class="flex min-w-0 flex-wrap items-center gap-x-xs">
			<p
				role="status"
				class={[
					"min-w-0 typography-paragraph-small",
					failure ? "text-foreground-danger" : "text-foreground-muted"
				]}
			>
				{failure || notice || "Only apply CSS you trust."}
				{#if notice === appliedNotice}<Link href={resolve("/timeline")}>View timeline</Link
					>{/if}
			</p>
			{#if undo}
				<Button variant="ghost" size="small" icon={UndoIcon} onclick={undoChange}
					>Undo</Button
				>
			{/if}
		</div>
		<div class="flex shrink-0 items-center gap-xs lg:self-end">
			<ThemeStrings css={draft} onimport={importDraft} />
			<ButtonGroup class="after:hidden">
				<Button variant="primary" disabled={!!invalid} onclick={applyDraft}
					>Apply theme</Button
				>
				<Dropdown
					variant="button"
					square
					buttonVariant="primary"
					align="right"
					label="More theme actions"
				>
					{#snippet trigger()}<ChevronDown class={buttonIcon()} />{/snippet}
					<DropdownItem onclick={externalResources}>
						{allowExternal ? "Disable external resources" : "Allow external resources"}
					</DropdownItem>
					<DropdownItem onclick={resetTheme}>Reset custom CSS</DropdownItem>
					<DropdownItem
						href={resolve("/settings/appearance?notheme=1" as "/settings/appearance")}
						data-sveltekit-reload>Reopen without custom CSS</DropdownItem
					>
				</Dropdown>
			</ButtonGroup>
		</div>
	</footer>
</div>

<ConfirmModal
	bind:open={confirmDraft}
	title={draftAction?.title ?? ""}
	description={draftAction?.description}
	confirmLabel={draftAction?.label ?? ""}
	onconfirm={() => {
		confirmDraft = false;
		draftAction?.run();
	}}
/>

<ConfirmModal
	bind:open={confirmExternal}
	title="Allow external resources for this theme?"
	description="This theme can load stylesheets, fonts and images from other sites. Those sites can see your requests and change what they serve. Editing keeps this on. Loading a string or starter turns it off."
	confirmLabel="Allow"
	variant="primary"
	onconfirm={() => {
		confirmExternal = false;
		allowExternal = true;
	}}
/>
