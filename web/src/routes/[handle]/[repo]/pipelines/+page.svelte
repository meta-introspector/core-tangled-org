<script lang="ts">
	import PipelineList from "#lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "#lib/components/repo/pipelines/PipelineToolbar.svelte";
	import { Skeleton } from "skullet/svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { skeletonPipelines } from "#lib/components/repo/pipelines/PipelineList.samples.ts";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import Error from "#lib/components/ui/Error.svelte";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.spindleError, data.pipelines, data.filtered));
</script>

<ListPanel>
	{#snippet toolbar()}
		<Skeleton data={data.repo} sample={chromeRepo} errorMessage={rethrow}>
			{#snippet children(repo)}
				<PipelineToolbar
					ownerHandle={repo.ownerHandle}
					repoName={repo.name}
					filter={data.filter}
					total={data.total}
				/>
			{/snippet}
		</Skeleton>
	{/snippet}

	<Skeleton
		data={listed}
		sample={[chromeRepo, null, skeletonPipelines, false]}
		label="Loading pipelines"
		errorMessage={rethrow}
	>
		{#snippet children([repo, spindleError, pipelines, filtered])}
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
					{pipelines}
					{filtered}
					forkLabels={data.forkLabels}
				/>
				<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
			{/if}
		{/snippet}
	</Skeleton>
</ListPanel>
