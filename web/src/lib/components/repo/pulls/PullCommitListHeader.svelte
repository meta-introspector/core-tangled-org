<script lang="ts">
	import type { Snippet } from "svelte";
	import Layers from "$icon/layers";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import Tag from "#lib/components/ui/Tag.svelte";
	import PullVersionList from "#lib/components/repo/pulls/PullVersionList.svelte";
	import { type Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { PullSubmission } from "#lib/api/index.ts";

	interface Props {
		commits: CommitSummary[];
		versions?: PullSubmission[];
		versionRange?: Range;
		oncommitVersions?: (range: Range) => void;
		actions?: Snippet;
	}

	let { versions, commits, versionRange, oncommitVersions, actions }: Props = $props();
</script>

<div class="flex justify-between">
	<div class="flex items-center gap-xs px-sm py-2xs">
		<Layers class="size-3.5" />
		<span>Commits</span>
		<Tag color="inset">{commits.length}</Tag>
	</div>
	<div class="flex gap-xs">
		{@render actions?.()}
		{#if versions && versionRange}
			<PullVersionList {versions} range={versionRange} oncommit={oncommitVersions} />
		{/if}
	</div>
</div>
