<script lang="ts">
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import WorkflowRunSkeleton from "#lib/components/repo/pipelines/WorkflowRunSkeleton.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { pipelineCard } from "#lib/seo/og.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { retryPipeline } from "#lib/api/pipelineActions.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { getAuth } from "#lib/auth.svelte.ts";

	let { data } = $props();

	const auth = getAuth();

	const run = $derived(
		joined(data.repo, data.pipeline, data.workflow, data.spindle, data.viewerAccess)
	);

	const retry = async (
		repo: { repoDid?: string; knot?: string },
		spindle: string,
		id: string
	) => {
		const agent = auth.agent;
		const target = spindleTargetOf(repo);
		if (!agent) throw new Error("Sign in to retry this pipeline.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		return retryPipeline(agent, new URL(serviceUrlFor(spindle)), target, id);
	};
</script>

<Skeleton data={run} errorMessage={rethrow}>
	{#snippet skeleton()}
		<WorkflowRunSkeleton />
	{/snippet}
	{#snippet children([repo, pipeline, workflow, spindle, access])}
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
			retry={access.canPush ? () => retry(repo, spindle, pipeline.id) : undefined}
		/>
	{/snippet}
</Skeleton>
