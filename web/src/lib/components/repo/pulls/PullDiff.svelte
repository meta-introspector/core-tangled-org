<script lang="ts">
	import FileDiff from "$icon/file-diff";
	import FileCode from "$icon/file-code";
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
	import DiffFileTree from "$lib/components/repo/DiffFileTree.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import PullDiffFiles from "./PullDiffFiles.svelte";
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
		stickyTop?: "page" | "viewport";
	}

	let {
		deps,
		diff,
		error,
		loading = false,
		initialDiffStyle = "unified",
		downloadUrls,
		stickyTop = "page"
	}: Props = $props();

	let treeOpen = $state(true);
	let allOpen = $state(true);
	let diffStyle = $derived<DiffStyle>(initialDiffStyle);
</script>

<Card padding="none" class="flex gap-2 px-2 pb-4">
	<!-- file tree -->
	{#if treeOpen}
		<aside
			class={[
				"sticky flex w-fit max-w-80 min-w-40 shrink-0 flex-col self-start",
				stickyTop === "viewport"
					? "top-0 max-h-svh]"
					: "top-11 max-h-[calc(100vh-3.75rem)]"
			]}
		>
			<div
				class={[
					"sticky flex min-h-14 items-center bg-background-default py-2",
					stickyTop === "viewport" ? "top-0" : "top-11"
				]}
			>
				<Button icon={PanelLeftClose} onclick={() => (treeOpen = false)} />
			</div>
			<div class="min-h-0 flex-1 overflow-y-auto typography-paragraph-small">
				{#if diff}
					<DiffFileTree files={diff.files} />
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
			class={[
				"sticky z-20 flex min-h-14 items-center justify-between bg-background-default py-2",
				stickyTop === "viewport" ? "top-0" : "top-11"
			]}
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
							<Separator variant="dot" class="px-1" />{diff.truncated} not rendered
						{/if}
					</span>
				{/if}
			</div>
			<div class="flex gap-2">
				{#if downloadUrls}
					<span class="inline-flex gap-2">
						<Button
							href={downloadUrls.patch as "/"}
							data-sveltekit-reload
							icon={FileCode}
							aria-label="Download patch"
							><span class="hidden sm:inline" aria-hidden="true">Download patch</span
							></Button
						>
						<Button
							href={downloadUrls.diff as "/"}
							data-sveltekit-reload
							icon={FileDiff}
							aria-label="Download diff"
							><span class="hidden sm:inline" aria-hidden="true">Download diff</span
							></Button
						>
					</span>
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
		<!-- plugs rounding gaps between the sticky toolbar and file headers -->
		<div
			class={["sticky -mb-6 h-6", stickyTop === "viewport" ? "top-7.5" : "top-18.5"]}
			aria-hidden="true"
		></div>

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
				<PullDiffFiles {deps} {diff} {diffStyle} {allOpen} {stickyTop} />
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
