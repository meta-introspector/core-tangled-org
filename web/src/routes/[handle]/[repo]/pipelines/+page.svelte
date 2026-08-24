<script lang="ts">
	import PipelineList from "$lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "$lib/components/repo/pipelines/PipelineToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoPipelinesPipelinelistDefault from "$lib/bones/repo-pipelines-pipelinelist--default.bones.json";
	import repoPipelinesPipelinetoolbarAll from "$lib/bones/repo-pipelines-pipelinetoolbar--all.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import Error from "$lib/components/ui/Error.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoPipelinesPipelinetoolbarAll} />
		<Bones
			capture={repoPipelinesPipelinelistDefault}
			repeat={5}
			class="mt-2 flex flex-col gap-4"
		/>
	{/snippet}
	<!-- an await at script level suspends the whole navigation batch; below the
	     boundary the skeleton paints instead -->
	{@const repo = await data.repo}
	<TabPanel padded={false} class="p-4">
		<PipelineToolbar
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			filter={data.filter}
			total={data.total}
		/>
	</TabPanel>

	<div class="mt-2">
		<Pending>
			{#snippet skeleton()}
				<Bones
					capture={repoPipelinesPipelinelistDefault}
					repeat={5}
					class="flex flex-col gap-4"
				/>
			{/snippet}
			{@const spindleError = await data.spindleError}
			{#if spindleError}
				<Error label={spindleError} />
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
			{/if}
		</Pending>
	</div>
</Pending>
