<script lang="ts">
	import PipelineList from "$lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "$lib/components/repo/pipelines/PipelineToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import repoPipelinesPipelinelistDefault from "$lib/bones/repo-pipelines-pipelinelist--default.bones.json";
	import repoPipelinesPipelinetoolbarAll from "$lib/bones/repo-pipelines-pipelinetoolbar--all.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import Error from "$lib/components/ui/Error.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<TabPanel padded={false}>
			<Bones capture={repoPipelinesPipelinetoolbarAll} class="p-4" />
			<Bones
				capture={repoPipelinesPipelinelistDefault}
				repeat={5}
				class="flex flex-col divide-y divide-border-default"
			/>
		</TabPanel>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<TabPanel padded={false}>
		<div class="border-b border-border-default p-4">
			<PipelineToolbar
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				filter={data.filter}
				total={data.total}
			/>
		</div>

		<Pending>
			{#snippet skeleton()}
				<Bones
					capture={repoPipelinesPipelinelistDefault}
					repeat={5}
					class="flex flex-col divide-y divide-border-default"
				/>
			{/snippet}
			{@const spindleError = await data.spindleError}
			{#if spindleError}
				<div class="p-4">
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
				<RoutePagination page={data.page} pageCount={data.pageCount} />
			{/if}
		</Pending>
	</TabPanel>
</Pending>
