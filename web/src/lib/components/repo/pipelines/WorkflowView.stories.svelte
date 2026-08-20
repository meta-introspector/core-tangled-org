<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { WorkflowSummary } from "$lib/components/repo/types";
	import WorkflowView from "./WorkflowView.svelte";
	import {
		longWorkflowLog,
		pipelines,
		runningWorkflowLog,
		workflowLog
	} from "$fixtures/pipelines";

	const [running, mixed, passed] = pipelines;

	// the spindle rejected this one before it could produce output, so the banner
	// carries the whole story and the log pane stays empty
	const refused: WorkflowSummary = {
		name: "deploy",
		status: "failed",
		duration: 0,
		error: 'spindle refused the workflow\nunknown engine "nixery"\nsupported engines: docker, microvm\nsee docs.tangled.org/pipelines.html'
	};
	const refusedRun = { ...mixed, workflows: [...mixed.workflows, refused] };

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowView",
		component: WorkflowView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			pipeline: passed,
			workflow: passed.workflows[0],
			steps: workflowLog,
			status: "done" as const
		}
	});
</script>

<Story name="Default" />
<!-- run still going: the open step keeps counting and the sidebar shows pending siblings -->
<Story
	name="Streaming"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		steps: runningWorkflowLog,
		status: "streaming"
	}}
/>
<!-- failed workflow, single-line spindle error above the logs -->
<Story name="Failed workflow" args={{ pipeline: mixed, workflow: mixed.workflows[1] }} />
<!-- multi-line error, and no logs to show for it -->
<Story
	name="Workflow error details"
	args={{ pipeline: refusedRun, workflow: refused, steps: [] }}
/>
<!-- 4k lines virtualized inside the log pane -->
<Story name="Long log" args={{ steps: longWorkflowLog }} />
<!-- connected, no frames yet -->
<Story
	name="Waiting"
	args={{ pipeline: running, workflow: running.workflows[2], steps: [], status: "connecting" }}
/>
<!-- socket dropped mid-stream -->
<Story name="Reconnecting" args={{ status: "connecting" }} />
<Story name="Stream error" args={{ steps: [], error: "workflow not found" }} />
