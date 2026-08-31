<script lang="ts">
	import Download from "$icon/download";
	import PanelLeftClose from "$icon/panel-left-close";
	import ListTree from "$icon/list-tree";
	import LoaderCircle from "$icon/loader-circle";
	import SquareSplitHorizontal from "$icon/square-split-horizontal";
	import SquareSplitVertical from "$icon/square-split-vertical";
	import FoldVertical from "$icon/fold-vertical";
	import UnfoldVertical from "$icon/unfold-vertical";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import PullDiffFileList from "./PullDiffFileList.svelte";
	import PullFileTree from "./PullFileTree.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import type { PullDiff, PullDiffDeps } from "$lib/api/pullDiff";

	interface Props {
		deps: PullDiffDeps;
		// absent while loading and on an error
		diff?: PullDiff;
		error?: string;
		loading?: boolean;
		initialDiffStyle?: DiffStyle;
		downloadUrls?: { patch: string; diff: string };
	}

	let {
		deps,
		diff,
		error,
		loading = false,
		initialDiffStyle = "unified",
		downloadUrls
	}: Props = $props();

	let treeOpen = $state(true);
	let allOpen = $state(true);
	let diffStyle = $derived<DiffStyle>(initialDiffStyle);
</script>

<div class="flex gap-2 rounded-sm border border-border-default bg-background-default px-2 pb-4">
	<!-- file tree -->
	{#if treeOpen}
		<aside
			class="sticky top-11 flex max-h-[calc(100vh-3.75rem)] w-fit min-w-40 max-w-80 shrink-0 flex-col self-start"
		>
			<div class="sticky top-11 bg-background-default py-2">
				<Button icon={PanelLeftClose} onclick={() => (treeOpen = false)} />
			</div>
			<div class="min-h-0 flex-1 overflow-y-auto typography-paragraph-small">
				{#if diff}
					<PullFileTree files={diff.files} />
				{:else if loading}
					<span class="text-foreground-subtle">
						<LoaderCircle class="inline-flex size-4 animate-spin" aria-hidden="true" />
						loading...
					</span>
				{/if}
			</div>
		</aside>
	{/if}
	<!-- diffs -->
	<div class="min-w-0 flex-1">
		<div
			class="sticky top-11 z-20 flex items-center justify-between bg-background-default py-2"
		>
			<div class="flex items-center gap-3">
				{#if !treeOpen}
					<Button icon={ListTree} onclick={() => (treeOpen = true)} />
				{/if}
				{#if diff}
					<DiffStatPill stat={diff.stat} />
					<span class="text-foreground-muted">
						{diff.files.length} changed {diff.files.length === 1 ? "file" : "files"}
						{#if diff.truncated > 0}
							&middot; {diff.truncated} not rendered
						{/if}
					</span>
				{/if}
			</div>
			<div class="flex gap-2">
				{#if downloadUrls}
					<ButtonGroup spaced class="hidden md:inline-flex">
						<Button
							href={downloadUrls.patch as "/"}
							data-sveltekit-reload
							icon={Download}
						>
							.patch
						</Button>
						<Button
							href={downloadUrls.diff as "/"}
							data-sveltekit-reload
							icon={Download}
						>
							.diff
						</Button>
					</ButtonGroup>
				{/if}
				<Button
					icon={allOpen ? FoldVertical : UnfoldVertical}
					title={allOpen ? "Collapse all" : "Expand all"}
					onclick={() => (allOpen = !allOpen)}
				/>
				<ButtonGroup>
					<Button
						icon={SquareSplitVertical}
						title="Unified diff"
						onclick={() => (diffStyle = "unified")}
						{...segmentProps(diffStyle !== "split")}
					>
						Unified
					</Button>
					<Button
						icon={SquareSplitHorizontal}
						title="Split diff"
						onclick={() => (diffStyle = "split")}
						{...segmentProps(diffStyle === "split")}
					>
						Split
					</Button>
				</ButtonGroup>
			</div>
		</div>
		<!-- sits just above the first file header's sticky position (top-24.5). the
		     toolbar above assumes a fixed height, which can be off by a few pixels
		     at some viewport sizes; this shim plugs the resulting gap so the diff
		     scrolling underneath doesn't peek through. harmless when there's no gap:
		     the toolbar's higher z-index paints over it. -->
		<div class="sticky top-18.5 -mb-6 h-6 bg-background-default" aria-hidden="true"></div>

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
				<PullDiffFileList {deps} {diff} {diffStyle} {allOpen} />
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
</div>
