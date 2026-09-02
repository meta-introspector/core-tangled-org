<script lang="ts">
	import type { Snippet } from "svelte";
	import Layers from "$icon/layers";
	import Circle from "$icon/circle";
	import type { CommitSummary } from "$lib/components/repo/types";
	import Tag from "$lib/components/ui/Tag.svelte";
	import PullVersionList from "$lib/components/repo/pulls/PullVersionList.svelte";
	import { type Range } from "$lib/components/ui/RangeSelector.svelte";
	import type { PullSubmission } from "$lib/api";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		versions: PullSubmission[];
		commits: CommitSummary[];
		versionRange: Range;
		oncommitVersions: (range: Range) => void;
		actions?: Snippet;
	}

	let { versions, commits, versionRange, oncommitVersions, actions }: Props = $props();

	const isInterdiff = $derived(versionRange.start != versionRange.end);
</script>

<div class="flex justify-between">
	<div class="flex items-center gap-2 px-3 py-1">
		<Layers class="size-4" />
		<span>Commits</span>
		<Tag color="gray" size="regular">{commits.length}</Tag>
		{#if isInterdiff}
			<Tag icon={Circle} color="highlight" size="regular">Interdiff</Tag>
		{/if}
	</div>
	<div class="flex gap-2">
		{#if actions}
			{@render actions()}
			<Separator orientation="vertical" />
		{/if}
		<PullVersionList {versions} range={versionRange} oncommit={oncommitVersions} />
	</div>
</div>
