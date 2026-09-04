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
	import DiffFileTree from "$lib/components/repo/DiffFileTree.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import PullDiffFiles from "$lib/components/repo/pulls/PullDiffFiles.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import type { PatchStream } from "$lib/api/patchStream";
	import type { PullDiff, PullDiffDeps } from "$lib/api/pullDiff";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import repoPullsPulldiffSkeletonFixture from "$lib/bones/repo-pulls-pulldiff--skeleton-fixture.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";

	interface Props {
		deps: PullDiffDeps;
		// absent while loading and on an error
		diff?: PullDiff;
		error?: string;
		loading?: boolean;
		/** the style to open with, and the live one when the route owns it */
		diffStyle?: DiffStyle;
		/** set when the route persists the style in its url: the buttons become
		    links and this component stops keeping a second copy of the setting */
		styleHref?: (style: DiffStyle) => string;
		downloadUrls?: { patch: string; diff: string };
		/** where the whole diff can be fetched in one go, preferred over the download url */
		patchUrl?: string;
		/** a patch already streaming in parallel with the file list */
		patch?: PatchStream;
		stickyTop?: "page" | "viewport";
	}

	let {
		deps,
		diff,
		error,
		loading = false,
		diffStyle: routeStyle = "unified",
		styleHref,
		downloadUrls,
		patchUrl,
		patch,
		stickyTop = "page"
	}: Props = $props();

	let treeOpen = $state(true);
	// only pages without a url for it keep the style here, so the toolbar and the
	// address bar can never disagree
	let localStyle = $state<DiffStyle>(routeStyle);
	const diffStyle = $derived(styleHref ? routeStyle : localStyle);

	// the scroller lives two levels down; the page's conflict list and this
	// component's file tree both reach it through here
	let files = $state<{ jumpToFile: (path: string) => number | undefined }>();
	export const jumpToFile = (path: string): number | undefined => files?.jumpToFile(path);

	let openStates = $state<Record<string, boolean>>({});
	const isOpen = (key: string) => openStates[key] ?? true;
	const allOpen = $derived((diff?.files ?? []).every((file) => isOpen(file.key)));
	const setAllOpen = (open: boolean) => {
		openStates = Object.fromEntries((diff?.files ?? []).map((file) => [file.key, open]));
	};
</script>

{#if loading && !diff}
	<Bones capture={repoPullsPulldiffSkeletonFixture} />
{:else}
	<Card padding="none" class="flex gap-2 px-2">
		<!-- file tree -->
		{#if treeOpen}
			<aside
				class={[
					"sticky flex w-80 shrink-0 flex-col self-start",
					stickyTop === "viewport"
						? "top-0 max-h-svh"
						: "top-11 max-h-[calc(100vh-3.75rem)]"
				]}
			>
				<div
					class={[
						"sticky flex min-h-14 items-center bg-background-default py-2",
						stickyTop === "viewport" ? "top-0" : "top-11"
					]}
				>
					<Button
						icon={PanelLeftClose}
						title="Collapse file tree"
						onclick={() => (treeOpen = false)}
						variant="ghost"
					/>
				</div>
				<div class="min-h-0 flex-1 scrollbar-gutter-stable overflow-y-auto">
					{#if diff}
						<DiffFileTree files={diff.files} onSelect={jumpToFile} />
					{/if}
				</div>
			</aside>
			<Separator orientation="vertical" />
		{/if}
		<!-- diffs: a sized flex column, so the scroller takes exactly the room the
		     toolbar leaves. a fixed height cannot: the toolbar wraps on narrow
		     windows and the difference paints as dead space under the last card -->
		<div
			class={[
				"flex min-w-0 flex-1 flex-col self-start",
				stickyTop === "viewport" ? "h-svh" : "h-[calc(100vh-3.75rem)]"
			]}
		>
			<div
				class={[
					// nowrap: a wrapped toolbar grows past the space the file
					// headers dock under. not sticky: the scroll is virtualized
					// inside the container below, so stickiness only ever
					// covered the docked file headers
					"flex min-h-14 flex-nowrap items-center justify-between gap-2 bg-background-default py-2"
				]}
			>
				<div class="{treeOpen ? 'pl-1' : ''} flex items-center gap-3">
					{#if !treeOpen}
						<Button
							title="Expand file tree"
							icon={ListTree}
							onclick={() => (treeOpen = true)}
							variant="ghost"
						/>
					{/if}
					{#if diff}
						<DiffStatPill stat={diff.stat} />
						<span class="text-foreground-muted">
							{diff.files.length} changed {diff.files.length === 1 ? "file" : "files"}
						</span>
					{/if}
				</div>
				<div class="flex gap-2">
					<Button
						icon={allOpen ? FoldVertical : UnfoldVertical}
						title={allOpen ? "Collapse lines" : "Expand lines"}
						onclick={() => setAllOpen(!allOpen)}
						variant="ghost">{allOpen ? "Collapse" : "Expand"}</Button
					>
					{#if downloadUrls}
						<Dropdown
							variant="button"
							buttonVariant="ghost"
							align="right"
							label="Download commit"
						>
							{#snippet trigger()}
								<FileDown />
								Download commit
							{/snippet}
							<DropdownItem
								href={downloadUrls.patch as "/"}
								data-sveltekit-reload
								icon={FileCode}
								aria-label="As a patch file"
								><span class="hidden sm:inline" aria-hidden="true"
									>As a patch file</span
								>
							</DropdownItem>
							<DropdownItem
								href={downloadUrls.diff as "/"}
								data-sveltekit-reload
								icon={FileDiff}
								aria-label="As a diff file"
								><span class="hidden sm:inline" aria-hidden="true"
									>As a diff file</span
								>
							</DropdownItem>
						</Dropdown>
					{/if}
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
								{...segmentProps(diffStyle === style)}
							>
								{style === "split" ? "Split" : "Unified"}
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
					<PullDiffFiles
						{deps}
						{diff}
						{diffStyle}
						{patch}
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
{/if}
