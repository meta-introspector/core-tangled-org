<script lang="ts">
	import { onMount, tick } from "svelte";
	import { browser } from "$app/env";
	import LayoutDashboard from "$icon/layout-dashboard";
	import BookMarked from "$icon/book-marked";
	import CircleDot from "$icon/circle-dot";
	import GitPullRequest from "$icon/git-pull-request";
	import UserRound from "$icon/user-round";
	import ChevronDown from "$icon/chevron-down";
	import SquareMousePointer from "$icon/square-mouse-pointer";
	import Sun from "$icon/sun";
	import Moon from "$icon/moon";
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
	import Combobox from "#lib/components/ui/Combobox.svelte";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Link from "#lib/components/ui/Link.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import Tabs from "#lib/components/ui/Tabs.svelte";
	import Select from "#lib/components/ui/Select.svelte";
	import { validateCSS } from "#lib/customTheme.ts";
	import {
		readInstalledTheme,
		revokeThemeResources,
		saveTheme,
		watchThemeStorage
	} from "#lib/customThemeClient.ts";
	import type { RuleTarget } from "#routes/settings/appearance/inspectTarget.ts";
	import { hookRule, selectorAt, themeRules } from "#routes/settings/appearance/hookRule.ts";
	import {
		pageChoices,
		previewPages,
		type PreviewPage
	} from "#routes/settings/appearance/previewPages.ts";
	import ThemePreview from "#routes/settings/appearance/ThemePreview.svelte";
	import ThemeStrings from "#routes/settings/appearance/ThemeStrings.svelte";
	import { starters, template } from "#routes/settings/appearance/starters.ts";

	const installed = browser ? readInstalledTheme() : null;
	let draft = $state(installed?.css ?? template);
	let installedSource = installed?.css;
	let allowExternal = $state(false);
	let confirmExternal = $state(false);
	const selectedStarter = $derived(starters.find(({ css }) => css === draft));
	let mode = $state<"light" | "dark">("light");
	let revision = $state(0);
	let editor = $state<ReturnType<typeof PierreEditor>>();
	let inspect = $state(false);
	const icons = {
		dashboard: LayoutDashboard,
		repository: BookMarked,
		issue: CircleDot,
		pull: GitPullRequest,
		profile: UserRound
	};
	let pane = $state<"code" | "preview">("code");
	let scene = $state<PreviewPage>("pull");
	const previewTabs = pageChoices.map((id) => ({
		id,
		label: previewPages[id],
		icon: icons[id],
		select: () => (scene = id)
	}));
	let caret = $state<number>();
	const sheet = $derived(parseThemeCSS(draft));
	const sources = $derived(colorSources(draft, sheet));
	const rules = $derived(themeRules(draft, sheet));
	const activeSelector = $derived(selectorAt(rules, caret));
	let notice = $state("");
	let failure = $state("");
	let preview = $state("");
	let colorPreview = $state<string>();
	let sampled = $state.raw<{ source: string; tokens: ColorToken[] }>();
	const siteMode = () => (document.documentElement.classList.contains("dark") ? "dark" : "light");
	const previewSource = $derived(colorPreview ?? draft);

	const invalid = $derived.by(() => {
		try {
			validateCSS(previewSource, allowExternal);
			return "";
		} catch (error) {
			return error instanceof Error ? error.message : "Invalid CSS.";
		}
	});
	$effect(() => {
		if (!invalid) preview = previewSource;
	});

	onMount(() => {
		mode = siteMode();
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

	function sampleColors(source: string, doc: Document) {
		if (source === draft) sampled = { source, tokens: resolveColors(doc, sources) };
	}

	function edit(css: string) {
		colorPreview = undefined;
		draft = css;
		notice = "";
		failure = "";
	}

	function blockExternal() {
		confirmExternal = false;
		allowExternal = false;
		preview = "";
	}

	function load(css: string) {
		blockExternal();
		installedSource = undefined;
		edit(css);
		revision++;
	}

	function selectStarter(value: string) {
		const starter = starters.find((item) => item.value === value);
		if (!starter) return;
		if ("mode" in starter) mode = starter.mode;
		load(starter.css);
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

	function save(css: string | null) {
		try {
			saveTheme(css, allowExternal);
			installedSource = css ?? undefined;
			if (css === null) load(template);
			failure = "";
			if (css === null) notice = "Custom CSS removed.";
			else if (new URL(location.href).searchParams.get("notheme") === "1")
				notice = "Theme saved. Custom CSS is off for this page.";
			else if (
				selectedStarter &&
				"mode" in selectedStarter &&
				selectedStarter.mode !== siteMode()
			) {
				notice = `${selectedStarter.label} saved. Switch the site to ${selectedStarter.mode} mode to see it.`;
			} else notice = "Theme applied in this browser.";
		} catch (error) {
			notice = "";
			failure = error instanceof Error ? error.message : "Could not save this theme.";
		}
	}
</script>

<Meta title="Appearance" noindex />

<div
	data-fill-viewport
	data-flush-bottom
	class="grid min-h-0 w-full flex-1 grid-rows-[auto_minmax(0,1fr)] gap-x-md gap-y-sm px-md py-sm lg:grid-cols-[minmax(22rem,2fr)_minmax(0,3fr)] lg:grid-rows-[minmax(0,1fr)] lg:px-xl"
>
	<header class="flex items-center justify-between gap-sm lg:hidden">
		<h1 class="typography-heading-4">Appearance</h1>
		<SegmentedControl label="Theme workspace" bind:value={pane}>
			<Segment value="code">Code</Segment>
			<Segment value="preview">Preview</Segment>
		</SegmentedControl>
	</header>
	<section class={["flex min-h-0 min-w-0 flex-col gap-sm", pane !== "code" && "max-lg:hidden"]}>
		<header class="flex min-h-9 shrink-0 flex-wrap items-center gap-x-md gap-y-xs">
			<h1 class="hidden typography-heading-4 lg:block">Appearance</h1>
			<Select
				rich
				class="w-52 max-w-full max-sm:w-44"
				align="left"
				label="Starter themes"
				placeholder="Choose template"
				options={starters}
				value={selectedStarter?.value ?? ""}
				onSelect={selectStarter}
			/>
		</header>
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
		<footer class="flex shrink-0 items-center justify-between gap-sm">
			<p
				role="status"
				class={[
					"min-w-0 typography-paragraph-small",
					failure ? "text-foreground-danger" : "text-foreground-muted"
				]}
			>
				{failure || notice || "Only apply CSS you trust."}
				{#if notice}<Link href={resolve("/timeline")}>View timeline</Link>{/if}
			</p>
			<div class="flex shrink-0 items-center gap-xs">
				<ThemeStrings css={draft} onimport={load} />
				<ButtonGroup class="after:hidden">
					<Button variant="primary" disabled={!!invalid} onclick={() => save(draft)}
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
							{allowExternal
								? "Disable external resources"
								: "Allow external resources"}
						</DropdownItem>
						<DropdownItem onclick={() => save(null)}>Reset custom CSS</DropdownItem>
						<DropdownItem
							href={resolve(
								"/settings/appearance?notheme=1" as "/settings/appearance"
							)}
							data-sveltekit-reload>Bypass custom CSS</DropdownItem
						>
					</Dropdown>
				</ButtonGroup>
			</div>
		</footer>
	</section>
	<section
		class={[
			"@container/preview flex min-h-0 min-w-0 flex-col",
			pane !== "preview" && "max-lg:hidden"
		]}
	>
		<div class="mb-sm flex min-h-9 shrink-0 items-center gap-xs">
			<h2 class="sr-only">Live preview</h2>
			<div class="mr-auto w-36 @[53rem]/preview:hidden">
				<Combobox
					filter={false}
					matchTriggerWidth
					label="Preview page"
					options={pageChoices.map((value) => ({
						value,
						label: previewPages[value]
					}))}
					bind:value={scene}
				/>
			</div>
			<Tabs
				tabs={previewTabs}
				active={scene}
				label="Preview page"
				class="hidden min-w-0 flex-1 translate-y-[calc(var(--spacing-sm)+2px)] self-end @[53rem]/preview:flex"
			/>
			<Button
				icon={SquareMousePointer}
				title="Click a component to edit its CSS, or focus it and press Enter"
				aria-pressed={inspect}
				class="aria-pressed:bg-background-inset aria-pressed:inset-ring-border-focus"
				onclick={() => (inspect = !inspect)}>Inspect</Button
			>
			<Button
				icon={mode === "light" ? Sun : Moon}
				title={mode === "light" ? "Switch to dark preview" : "Switch to light preview"}
				onclick={() => (mode = mode === "light" ? "dark" : "light")}
				>{mode === "light" ? "Light" : "Dark"}</Button
			>
		</div>
		<ThemePreview
			{allowExternal}
			view={scene}
			onnavigate={(view) => (scene = view)}
			css={preview}
			onsample={colorPreview === undefined && preview === draft ? sampleColors : undefined}
			{mode}
			{inspect}
			{activeSelector}
			oninspect={inspectHook}
		/>
	</section>
</div>

<ConfirmModal
	bind:open={confirmExternal}
	title="Allow external resources for this theme?"
	description="Stylesheets, fonts and images can load from other sites. Those sites can see your requests, and imported styles can change later. Editing this theme keeps the permission on. Loading a theme from a string or template turns it off."
	confirmLabel="Allow"
	variant="primary"
	onconfirm={() => {
		confirmExternal = false;
		allowExternal = true;
	}}
/>
