<script lang="ts">
	import { page } from "$app/state";
	import WorkflowRunView from "$lib/components/repo/pipelines/WorkflowRunView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<svelte:head>
	<title>{page.params.workflow} · Pipeline {page.params.pipeline} · Tangled</title>
</svelte:head>

<Pending>
	{@const repo = await data.repo}
	{@const pipeline = await data.pipeline}
	{@const workflow = await data.workflow}
	{@const spindle = await data.spindle}
	<WorkflowRunView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		{spindle}
		{pipeline}
		{workflow}
	/>
</Pending>
