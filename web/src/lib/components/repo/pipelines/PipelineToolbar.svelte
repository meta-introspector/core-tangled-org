<script lang="ts">
	import type { Snippet } from "svelte";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import Commit from "$icon/commit";
	import PullIcon from "$icon/pull";
	import PlayIcon from "$icon/play";
	import Pipeline from "$icon/pipeline";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ListToolbar from "#lib/components/ui/ListToolbar.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "#lib/bones/bones-loadingprimitives--count.bones.json";
	import type { PipelineFilter } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineSearch from "#lib/components/repo/pipelines/PipelineSearch.svelte";
	import { formatCount, plural } from "#lib/format.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		filter: PipelineFilter;
		total: number | Promise<number>;
		action?: Snippet;
	}

	let { ownerHandle, repoName, filter, total, action }: Props = $props();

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
			<Segment value="all" collapsible icon={Pipeline}>All</Segment>
			<Segment value="push" collapsible icon={Commit}>Push</Segment>
			<Segment value="pull_request" collapsible icon={PullIcon}>
				<!-- nbsp: a plain space between the spans gets collapsed away -->
				Pull<span class="hidden sm:inline">&nbsp;request</span>
			</Segment>
			<Segment value="manual" collapsible icon={PlayIcon}>Manual</Segment>
		</SegmentedControl>
	{/snippet}

	{#snippet trailing()}
		<Pending>
			{#snippet skeleton()}
				<span class={count}>
					<PlayIcon class="size-3.5 shrink-0" aria-hidden="true" />
					<Bones
						capture={bonesLoadingprimitivesCount}
						class="inline-block w-5 align-middle"
					/>
					pipeline runs
				</span>
			{/snippet}
			{@const value = await total}
			{#if value > 0}
				<span class={count}>
					<PlayIcon class="size-3.5 shrink-0" aria-hidden="true" />
					{formatCount(value)} pipeline {plural(value, "run", "runs")}
				</span>
			{/if}
		</Pending>
		{@render action?.()}
	{/snippet}
</ListToolbar>
