<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Layers2 from "$icon/layers-2";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ListToolbar from "#lib/components/ui/ListToolbar.svelte";
	import type { PipelineFilter } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineSearch from "#lib/components/repo/pipelines/PipelineSearch.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		filter: PipelineFilter;
	}

	let { ownerHandle, repoName, filter }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pipelines`);

	const segmentHref = (kind: PipelineFilter) => {
		const query = page.url.searchParams.get("q");
		const suffix = query ? `&q=${encodeURIComponent(query)}` : "";
		return resolve(`${base}?trigger=${kind}${suffix}` as "/");
	};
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
</ListToolbar>
