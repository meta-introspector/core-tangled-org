<script lang="ts">
	import { page } from "$app/state";
	import PipelineList from "#lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "#lib/components/repo/pipelines/PipelineToolbar.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { Skeleton } from "skullet/svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { skeletonPipelines } from "#lib/components/repo/pipelines/PipelineList.samples.ts";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import Error from "#lib/components/ui/Error.svelte";

	let { data } = $props();
</script>

{#snippet listSkeleton()}
	<Skeleton loading>
		<PipelineList ownerHandle="" ownerDid="" repoName="" pipelines={skeletonPipelines} />
	</Skeleton>
{/snippet}

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Skeleton loading>
					<PipelineToolbar ownerHandle="" repoName="" filter="all" total={6} />
				</Skeleton>
			{/snippet}
			{@render listSkeleton()}
		</ListPanel>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<ListPanel>
		{#snippet toolbar()}
			<PipelineToolbar
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				filter={data.filter}
				total={data.total}
			/>
		{/snippet}

		<Pending key={page.url.search}>
			{#snippet skeleton()}
				{@render listSkeleton()}
			{/snippet}
			{@const spindleError = await data.spindleError}
			{#if spindleError}
				<div class="p-md">
					<Error label={spindleError} />
				</div>
			{:else}
				<PipelineList
					ownerHandle={repo.ownerHandle}
					ownerDid={repo.ownerDid}
					repoName={repo.name}
					spindle={repo.spindle}
					repoDid={repo.repoDid}
					filter={data.filter}
					pipelines={await data.pipelines}
					filtered={await data.filtered}
					forkLabels={data.forkLabels}
				/>
				<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
			{/if}
		</Pending>
	</ListPanel>
</Pending>
