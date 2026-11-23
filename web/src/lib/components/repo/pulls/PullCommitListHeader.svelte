<script lang="ts">
	import type { Snippet } from "svelte";
	import Layers from "$icon/layers";
	import RotateCcw from "$icon/rotate-ccw";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import Tag from "#lib/components/ui/Tag.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import { revIdHighlight } from "#lib/revIdHighlight.svelte.ts";
	import PullVersionList from "#lib/components/repo/pulls/PullVersionList.svelte";
	import {
		selectAll,
		selectsAll,
		type PullCommitSelection
	} from "#lib/components/repo/pulls/pullCommitSelection.ts";
	import { type Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { PullSubmission } from "#lib/api/index.ts";

	interface Props {
		commits: CommitSummary[];
		// the list's selection, so a narrowed diff can be widened back from here
		selection?: PullCommitSelection;
		versions?: PullSubmission[];
		versionRange?: Range;
		oncommitVersions?: (range: Range) => void;
		actions?: Snippet;
	}

	let { versions, commits, selection, versionRange, oncommitVersions, actions }: Props = $props();
</script>

<div class="flex justify-between">
	<div class="flex items-center gap-2xs">
		<div class="flex items-center gap-xs px-sm py-2xs">
			<Layers class="size-3.5" />
			<span>Commits</span>
			<Tag color="inset">{commits.length}</Tag>
		</div>
		{#if selection && !selectsAll(selection, commits)}
			<Button size="small" icon={RotateCcw} onclick={() => selectAll(selection, commits)}>
				Show all changes
			</Button>
		{/if}
	</div>
	<div class="flex gap-xs">
		{@render actions?.()}
		{#if versions && versionRange}
			<PullVersionList {versions} range={versionRange} oncommit={oncommitVersions} />
		{/if}
		<MoreMenu label="Commit list options" size="small" menuClass="w-64">
			<Toggle bind:checked={revIdHighlight.enabled} layout="block" class="min-h-8 px-xs">
				Highlight SHAs and change IDs
			</Toggle>
		</MoreMenu>
	</div>
</div>
