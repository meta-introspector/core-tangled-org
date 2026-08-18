<script lang="ts">
	import PipelineList from "$lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "$lib/components/repo/pipelines/PipelineToolbar.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import Error from "$lib/components/ui/Error.svelte";

	let { data } = $props();
</script>

<TabPanel padded={false} class="p-4">
	<PipelineToolbar
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		filter={data.filter}
		total={data.total}
	/>
</TabPanel>

<div class="mt-2">
	{#if data.spindleError}
		<Error label={data.spindleError} />
	{:else}
		<PipelineList
			ownerHandle={data.repo.ownerHandle}
			ownerDid={data.repo.ownerDid}
			repoName={data.repo.name}
			pipelines={data.pipelines}
			filtered={data.filtered}
			forkLabels={data.forkLabels}
		/>
	{/if}
</div>
