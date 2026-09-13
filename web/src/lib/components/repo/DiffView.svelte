<script lang="ts">
	import FileDiff from "$icon/file-diff";
	import FileCode from "$icon/file-code";
	import FileDown from "$icon/file-down";
	import PanelLeftClose from "$icon/panel-left-close";
	import ListTree from "$icon/list-tree";
	import LoaderCircle from "$icon/loader-circle";
	import SquareSplitHorizontal from "$icon/square-split-horizontal";
	import SquareSplitVertical from "$icon/square-split-vertical";
	import FoldVertical from "$icon/fold-vertical";
	import UnfoldVertical from "$icon/unfold-vertical";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import DiffFileTree from "$lib/components/repo/DiffFileTree.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import DiffFiles from "$lib/components/repo/DiffFiles.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import type { PatchStream } from "$lib/api/patchStream";
	import type { RepoDiff, RepoDiffDeps } from "$lib/api/repoDiff";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import repoDiffviewSkeletonFixture from "$lib/bones/repo-diffview--skeleton-fixture.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import { browser } from "$app/environment";
	import { tick } from "svelte";

	interface Props {
		deps: RepoDiffDeps;
		// absent while loading and on an error
		diff?: RepoDiff;
		error?: string;
		loading?: boolean;
		/** the style to open with, and the live one when the route owns it */
		diffStyle?: DiffStyle;
		/** set when the route persists the style in its url: the buttons become
		    links and this component stops keeping a second copy of the setting */
		styleHref?: (style: DiffStyle) => string;
		wrap?: boolean;
		downloadUrls?: { patch: string; diff: string };
		/** where the whole diff can be fetched in one go, preferred over the download url */
		patchUrl?: string;
		/** a patch already streaming in parallel with the file list */
		patch?: PatchStream;
		stickyOffset?: number;
	}

	let {
		deps,
		diff,
		error,
		loading = false,
		diffStyle: routeStyle = "unified",
		styleHref,
		wrap = $bindable(false),
		downloadUrls,
		patchUrl,
		patch,
		stickyOffset = 0
	}: Props = $props();

	const SM = 640;
	let treeToggled = $state<boolean | null>(null);
	const TREE_WIDTH = 250;
	const TREE_MIN_WIDTH = 200;
	const TREE_MAX_WIDTH = 560;
	let treeWidth = $state(TREE_WIDTH);
	let resizing = $state(false);
	const startResize = (event: PointerEvent) => {
		const handle = event.currentTarget as HTMLElement;
		const startX = event.clientX;
		const startWidth = treeWidth;
		handle.setPointerCapture(event.pointerId);
		resizing = true;
		const move = (moved: PointerEvent) => {
			treeWidth = Math.min(
				TREE_MAX_WIDTH,
				Math.max(TREE_MIN_WIDTH, startWidth + moved.clientX - startX)
			);
		};
		const stop = () => {
			resizing = false;
			handle.removeEventListener("pointermove", move);
			handle.removeEventListener("pointerup", stop);
			handle.removeEventListener("pointercancel", stop);
		};
		handle.addEventListener("pointermove", move);
		handle.addEventListener("pointerup", stop);
		handle.addEventListener("pointercancel", stop);
	};
	let shell = $state<HTMLDivElement>();
	let dock = $state(0);
	let diffScroll = $state(0);
	const HEADER_GAP = 8;
	const stickyTop = $derived(stickyOffset ? stickyOffset + HEADER_GAP : 0);
	const maxHeight = $derived(`calc(100svh - ${stickyTop}px)`);
	const dockOffset = $derived(stickyTop);
	const measureDock = () => {
		if (!shell) return;
		dock = window.scrollY + shell.getBoundingClientRect().top - dockOffset;
	};
	$effect(() => {
		const element = shell;
		if (!element) return;
		const measure = measureDock;
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(element);
		window.addEventListener("scroll", measure, { passive: true });
		window.addEventListener("resize", measure);
		return () => {
			observer.disconnect();
			window.removeEventListener("scroll", measure);
			window.removeEventListener("resize", measure);
		};
	});
	const dockTop = () => dock;
	// only pages without a url for it keep the style here, so the toolbar and the
	// address bar can never disagree
	let localStyle = $state<DiffStyle>(routeStyle);
	const diffStyle = $derived(styleHref ? routeStyle : localStyle);

	// the scroller lives two levels down; the page's conflict list and this
	// component's file tree both reach it through here
	let files = $state<{
		jumpToFile: (path: string) => number | undefined;
		resync: () => void;
	}>();
	export const jumpToFile = (path: string): number | undefined => files?.jumpToFile(path);

	const selectFromTree = (path: string): number | undefined => {
		if (!browser || window.innerWidth >= SM) return jumpToFile(path);
		treeToggled = false;
		void (async () => {
			await tick();
			files?.resync();
			await tick();
			measureDock();
			jumpToFile(path);
		})();
		return undefined;
	};

	let openStates = $state<Record<string, boolean>>({});
	const isOpen = (key: string) => openStates[key] ?? true;
	const allOpen = $derived((diff?.files ?? []).every((file) => isOpen(file.key)));
	const setAllOpen = (open: boolean) => {
		openStates = Object.fromEntries((diff?.files ?? []).map((file) => [file.key, open]));
	};
</script>

{#if loading && !diff}
	<Bones capture={repoDiffviewSkeletonFixture} />
{:else}
	<div bind:this={shell} class:select-none={resizing}>
		<Card
			padding="none"
			class="sticky flex gap-2 px-2"
			style="top: {stickyTop}px; max-height: {maxHeight}"
		>
			<!-- file tree -->
			{#if treeToggled !== false}
				<aside
					class="{treeToggled === null
						? 'hidden sm:flex'
						: 'flex'} min-h-0 w-full shrink-0 flex-col sm:w-(--tree-width)"
					style:--tree-width="{treeWidth}px"
				>
					<div class="flex min-h-12 items-center bg-background-default py-2">
						<Button
							icon={PanelLeftClose}
							title="Collapse file tree"
							onclick={() => (treeToggled = false)}
							variant="ghost"
							size="small"
						/>
					</div>
					<div
						class="min-h-0 shrink grow basis-auto scrollbar-gutter-stable overflow-y-auto"
					>
						{#if diff}
							<DiffFileTree files={diff.files} onSelect={selectFromTree} />
						{/if}
					</div>
				</aside>
				<div
					role="separator"
					aria-orientation="vertical"
					aria-valuenow={treeWidth}
					aria-valuemin={TREE_MIN_WIDTH}
					aria-valuemax={TREE_MAX_WIDTH}
					class="group hit-area-x-1 z-10 -mx-1 hidden w-2 shrink-0 cursor-ew-resize touch-none justify-center transition-colors duration-150 hover:bg-background-subtle sm:flex"
					onpointerdown={startResize}
					ondblclick={() => (treeWidth = TREE_WIDTH)}
				>
					<Separator
						orientation="vertical"
						class="transition-colors duration-150 group-hover:bg-border-strong"
					/>
				</div>
			{/if}
			<!-- diffs: a sized flex column, so the scroller takes exactly the room the
		     toolbar leaves -->
			<div
				class="{treeToggled === true
					? 'hidden sm:flex'
					: 'flex'} min-h-0 min-w-0 flex-1 flex-col"
			>
				<!-- nowrap: a wrapped toolbar grows past the space the file
			     headers dock under. the button labels drop out below the width
			     where the full toolbar still fits on that one line -->
				<div
					class="@container/toolbar flex min-h-12 flex-nowrap items-center justify-between gap-2 bg-background-default py-2"
				>
					<div class="{treeToggled === false ? '' : 'sm:pl-1'} flex items-center gap-3">
						{#if treeToggled !== true}
							<Button
								title="Expand file tree"
								icon={ListTree}
								onclick={() => (treeToggled = true)}
								variant="ghost"
								size="small"
								class={treeToggled === false ? undefined : "sm:hidden"}
							/>
						{/if}
						{#if diff}
							<DiffStatPill stat={diff.stat} size="small" />
							<span class="typography-paragraph-small text-foreground-muted">
								{diff.files.length} changed {diff.files.length === 1
									? "file"
									: "files"}
							</span>
						{/if}
					</div>
					<div class="flex items-center gap-2">
						<Button
							icon={allOpen ? FoldVertical : UnfoldVertical}
							title={allOpen ? "Collapse lines" : "Expand lines"}
							onclick={() => setAllOpen(!allOpen)}
							variant="ghost"
							size="small"
						>
							<span class="hidden @min-[42rem]/toolbar:inline"
								>{allOpen ? "Collapse" : "Expand"}</span
							>
						</Button>
						{#if downloadUrls}
							<Dropdown
								variant="button"
								buttonVariant="ghost"
								size="small"
								align="right"
								label="Download commit"
								title="Download commit"
							>
								{#snippet trigger()}
									<FileDown class="size-4" aria-hidden="true" />
									<span class="hidden @min-[42rem]/toolbar:inline"
										>Download commit</span
									>
								{/snippet}
								<DropdownItem
									href={downloadUrls.patch as "/"}
									data-sveltekit-reload
									icon={FileCode}>As a patch file</DropdownItem
								>
								<DropdownItem
									href={downloadUrls.diff as "/"}
									data-sveltekit-reload
									icon={FileDiff}>As a diff file</DropdownItem
								>
							</Dropdown>
						{/if}
						<Checkbox bind:checked={wrap} class="px-2 text-foreground-muted">
							Wrap
						</Checkbox>
						<ButtonGroup>
							{#each ["unified", "split"] as const as style (style)}
								<Button
									icon={style === "split"
										? SquareSplitHorizontal
										: SquareSplitVertical}
									title="{style === 'split' ? 'Split' : 'Unified'} diff"
									href={styleHref ? (styleHref(style) as "/") : undefined}
									data-sveltekit-replacestate
									data-sveltekit-noscroll
									onclick={styleHref ? undefined : () => (localStyle = style)}
									size="small"
									{...segmentProps(diffStyle === style)}
								>
									<span class="hidden @min-[42rem]/toolbar:inline"
										>{style === "split" ? "Split" : "Unified"}</span
									>
								</Button>
							{/each}
						</ButtonGroup>
					</div>
				</div>
				{#if error}
					<div
						class="flex min-h-32 items-center justify-center rounded-sm border border-border-danger bg-background-danger-subtle p-4 typography-paragraph-regular text-foreground-danger"
					>
						<span>{error}</span>
					</div>
				{:else if diff && diff.files.length > 0}
					<!-- a new diff gets a fresh fill pool by teardown, so a version switch
			     cannot show the previous version's text under a repeated file path -->
					{#key diff}
						<DiffFiles
							{deps}
							{diff}
							{diffStyle}
							{wrap}
							{patch}
							{dockTop}
							onScrollExtent={(max) => (diffScroll = max)}
							bind:this={files}
							{isOpen}
							onSetOpen={(key, open) => (openStates[key] = open)}
							patchUrl={patchUrl ?? downloadUrls?.diff}
						/>
					{/key}
				{:else if diff}
					<div
						class="flex min-h-32 items-center justify-center rounded-sm border border-border-default bg-background-info-subtle p-4 typography-paragraph-regular text-foreground-info"
					>
						<span>No change between two revisions.</span>
					</div>
				{:else}
					<div class="flex min-h-32 items-center justify-center text-foreground-subtle">
						<LoaderCircle class="inline-flex size-4 animate-spin" aria-hidden="true" />
					</div>
				{/if}
			</div>
		</Card>
		<div aria-hidden="true" style:height="{diffScroll}px"></div>
	</div>
{/if}
