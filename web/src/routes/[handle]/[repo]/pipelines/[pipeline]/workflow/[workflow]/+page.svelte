<script lang="ts">
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { pipelineCard } from "#lib/seo/og.ts";
	import repoPipelinesWorkflowrunviewSkeletonFixture from "#lib/bones/repo-pipelines-workflowrunview--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoPipelinesWorkflowrunviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{@const pipeline = await data.pipeline}
	{@const workflow = await data.workflow}
	{@const spindle = await data.spindle}
	<Meta
		title="{workflow.name} · Pipeline {pipeline.id} · {repo.ownerHandle}/{repo.name} · Tangled"
		description={`Workflow ${workflow.name} (${workflow.status}) in ${repo.ownerHandle}/${repo.name} on Tangled.`}
		image={pipelineCard(repo, pipeline, workflow, data.publicConfig.ogreUrl)}
	/>
	<WorkflowRunView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		{spindle}
		repoDid={repo.repoDid!}
		{pipeline}
		{workflow}
	/>
</Pending>
