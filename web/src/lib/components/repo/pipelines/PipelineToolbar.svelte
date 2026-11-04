<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Play from "$icon/play";
	import Layers2 from "$icon/layers-2";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ListToolbar from "#lib/components/ui/ListToolbar.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import type { PipelineFilter } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineSearch from "#lib/components/repo/pipelines/PipelineSearch.svelte";
	import { formatCount, plural } from "#lib/format.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		filter: PipelineFilter;
		total: number | Promise<number>;
	}

	let { ownerHandle, repoName, filter, total }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pipelines`);

	const segmentHref = (kind: PipelineFilter) => {
		const query = page.url.searchParams.get("q");
		const suffix = query ? `&q=${encodeURIComponent(query)}` : "";
		return resolve(`${base}?trigger=${kind}${suffix}` as "/");
	};

	const count =
		"flex items-center gap-xs typography-paragraph-small whitespace-nowrap text-foreground-muted md:mr-2.5 md:ml-xs";
</script>

<ListToolbar>
	{#snippet search()}
		<PipelineSearch {filter} />
	{/snippet}

	{#snippet filters()}
		<SegmentedControl value={filter} href={segmentHref} label="Trigger">
			<Segment value="all" collapsible icon={Layers2}>All</Segment>
			<Segment value="push" collapsible icon={GitCommitHorizontal}>Push</Segment>
			<Segment value="pull_request" collapsible icon={GitPullRequest}>
				<!-- nbsp: a plain space between the spans gets collapsed away -->
				Pull<span class="hidden sm:inline">&nbsp;request</span>
			</Segment>
		</SegmentedControl>
	{/snippet}

	{#snippet trailing()}
		<Skeleton data={total} sample={888} errorMessage={rethrow}>
			{#snippet children(value)}
				{#if value > 0}
					<span class={count}>
						<Play class="size-3.5 shrink-0" aria-hidden="true" />
						{formatCount(value)} pipeline {plural(value, "run", "runs")}
					</span>
				{/if}
			{/snippet}
		</Skeleton>
	{/snippet}
</ListToolbar>
