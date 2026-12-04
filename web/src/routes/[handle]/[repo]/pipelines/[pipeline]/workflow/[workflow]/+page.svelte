<script lang="ts">
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { ifPublic } from "#lib/api/public.ts";
	import { pipelineCard } from "#lib/seo/og.ts";
	import repoPipelinesWorkflowrunviewSkeletonFixture from "#lib/bones/repo-pipelines-workflowrunview--skeleton-fixture.bones.json";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { retryPipeline } from "#lib/api/pipelineActions.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { SPINDLE_IN_BROWSER } from "#lib/api/spindle.ts";
	import { invalidate } from "$app/navigation";
	import { onMount } from "svelte";

	let { data } = $props();

	onMount(() => {
		void Promise.resolve(data.spindleInBrowser).then(async (inBrowser) => {
			if (inBrowser) await invalidate(SPINDLE_IN_BROWSER);
		});
	});

	const auth = getAuth();

	const retry = async (
		repo: { repoDid?: string; knot?: string },
		spindle: string,
		id: string,
		workflowName?: string
	) => {
		const agent = auth.agent;
		const target = spindleTargetOf(repo);
		if (!agent) throw new Error("Sign in to retry this pipeline.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		return retryPipeline(
			agent,
			new URL(serviceUrlFor(spindle)),
			target,
			id,
			workflowName === undefined ? undefined : [workflowName]
		);
	};
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoPipelinesWorkflowrunviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{@const pipeline = await data.pipeline}
	{@const workflow = await data.workflow}
	{@const spindle = await data.spindle}
	{@const access = await data.viewerAccess}
	{#if pipeline && workflow && spindle}
		{@const title = `${workflow.name} · Pipeline ${pipeline.id} · ${repo.ownerHandle}/${repo.name} · Tangled`}
		{#if ifPublic(repo)}
			<Meta
				{title}
				description={`Workflow ${workflow.name} (${workflow.status}) in ${repo.ownerHandle}/${repo.name} on Tangled.`}
				image={pipelineCard(repo, pipeline, workflow, data.publicConfig.ogreUrl)}
			/>
		{:else}
			<PageTitle {title} />
		{/if}
		<WorkflowRunView
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			{spindle}
			repoDid={repo.repoDid!}
			{pipeline}
			{workflow}
			access={repo}
			retry={access.canPush
				? (workflowName) => retry(repo, spindle, pipeline.id, workflowName)
				: undefined}
		/>
	{:else}
		<Bones capture={repoPipelinesWorkflowrunviewSkeletonFixture} />
	{/if}
</Pending>
