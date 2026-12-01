<script lang="ts">
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import PipelineCard from "#lib/components/repo/pipelines/PipelineCard.svelte";
	import PipelineEmptyState from "#lib/components/repo/pipelines/PipelineEmptyState.svelte";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import {
		queryPipelines,
		spindleReader,
		toPipelineSummary,
		triggersOf
	} from "#lib/api/spindle.ts";
	import type { PipelineFilter } from "#lib/components/repo/pipelines/pipeline.ts";
	import { pollPipelineCollection } from "#lib/components/repo/pipelines/livePipelines.ts";
	import { untrack } from "svelte";
	import type { Did } from "@atcute/lexicons";
	import { listRows } from "#lib/components/ui/ListPanel.svelte";

	interface Props {
		ownerHandle: string;
		ownerDid: string;
		repoName: string;
		spindle?: string;
		repoDid?: string;
		access?: { knot?: string; private: boolean };
		filter?: PipelineFilter;
		pipelines: PipelineSummary[];
		filtered?: boolean;
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Record<string, string> | Promise<Record<string, string>>;
	}

	let {
		ownerHandle,
		ownerDid,
		repoName,
		pipelines,
		spindle,
		repoDid,
		access = { private: false },
		filter = "all",
		filtered = false,
		forkLabels
	}: Props = $props();

	let current = $state.raw(untrack(() => pipelines));
	$effect(() => {
		current = pipelines;
		if (!spindle || !repoDid) return;

		const repo = { ...access, repoDid };
		let reader: ReturnType<typeof spindleReader> | undefined;
		return pollPipelineCollection(
			pipelines,
			async (shown, signal) => {
				const ctx = await (reader ??= spindleReader(spindle, repo, fetch));
				if (!ctx) throw new Error("only the browser reads this spindle");
				const page = await queryPipelines(
					ctx,
					{
						repo: repoDid as Did,
						triggers: triggersOf(filter),
						limit: 30
					},
					{ signal }
				);
				const refreshed = new Map(
					(page.pipelines ?? [])
						.filter((pipeline) => pipeline.repo === repoDid)
						.map((pipeline) => {
							const summary = toPipelineSummary(pipeline, repoDid);
							return [summary.id, summary] as const;
						})
				);
				return shown.map((pipeline) => {
					const updated = refreshed.get(pipeline.id);
					return updated ? { ...pipeline, workflows: updated.workflows } : pipeline;
				});
			},
			(updated) => (current = updated)
		);
	});
</script>

{#if current.length > 0}
	<div class={listRows}>
		{#each current as pipeline (pipeline.id)}
			<PipelineCard
				{ownerHandle}
				{repoName}
				{pipeline}
				{forkLabels}
				rounded={false}
				border={false}
				background={false}
			/>
		{/each}
	</div>
{:else if filtered}
	<EmptyState message="No pipelines match your search." border={false} />
{:else}
	<PipelineEmptyState {ownerHandle} {ownerDid} {repoName} />
{/if}
