<script lang="ts">
	import { page } from "$app/state";
	import WorkflowRunView from "$lib/components/repo/pipelines/WorkflowRunView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoPipelinesWorkflowrunviewSkeletonFixture from "$lib/bones/repo-pipelines-workflowrunview--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<svelte:head>
	<title>{page.params.workflow} · Pipeline {page.params.pipeline} · Tangled</title>
</svelte:head>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoPipelinesWorkflowrunviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{@const pipeline = await data.pipeline}
	{@const workflow = await data.workflow}
	{@const spindle = await data.spindle}
	<WorkflowRunView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		{spindle}
		repoDid={repo.repoDid!}
		{pipeline}
		{workflow}
	/>
</Pending>
