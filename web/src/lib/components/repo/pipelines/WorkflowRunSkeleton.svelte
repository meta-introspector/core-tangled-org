<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { samplePipeline as pipeline } from "#lib/components/repo/pipelines/PipelineList.samples.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import PipelineCardContent from "#lib/components/repo/pipelines/PipelineCardContent.svelte";
	import WorkflowView from "#lib/components/repo/pipelines/WorkflowView.svelte";
</script>

<Skeleton loading>
	<Card padding="none" class="flex flex-col gap-xs p-md">
		<PipelineCardContent ownerHandle="" repoName="" {pipeline} link={true} />
	</Card>
	<div class="mt-xs">
		<WorkflowView
			ownerHandle=""
			repoName=""
			{pipeline}
			workflow={pipeline.workflows[0]}
			steps={[]}
			status="connecting"
		/>
	</div>
</Skeleton>
