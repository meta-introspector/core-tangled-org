<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { WorkflowSummary } from "$lib/components/repo/types";
	import WorkflowView from "./WorkflowView.svelte";
	import {
		cancelledWorkflowLog,
		createLogTail,
		failedWorkflowLog,
		longWorkflowLog,
		pipelines,
		runningWorkflowLog,
		workflowLog
	} from "$fixtures/pipelines";

	const [running, mixed, passed] = pipelines;
	const killed = pipelines[5];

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

<script lang="ts">
	import type { LogStep } from "./logs";

	// a log that actually grows, so a rail jump can be checked against a moving tail
	// instead of a fixed fixture
	const feed = () => {
		const tail = createLogTail();
		let steps = $state<LogStep[]>(tail.advance());
		$effect(() => {
			const timer = setInterval(() => {
				steps = tail.advance();
				if (tail.exhausted()) clearInterval(timer);
			}, 250);
			return () => clearInterval(timer);
		});
		return {
			get steps() {
				return steps;
			}
		};
	};

	const live = feed();
</script>

<!-- every step done: the rail under the active card carries a tick each -->
<Story name="Default" />
<!-- run still going: the open step keeps counting, the rail shimmers on it, and the
     sidebar shows pending siblings -->
<Story
	name="Streaming"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		steps: runningWorkflowLog,
		status: "streaming"
	}}
/>
<!-- failed workflow, single-line spindle error above the logs, and the rail marks the
     step it died on with a cross -->
<Story
	name="Failed workflow"
	args={{ pipeline: mixed, workflow: mixed.workflows[1], steps: failedWorkflowLog }}
/>
<!-- multi-line error, and no logs to show for it -->
<Story
	name="Workflow error details"
	args={{ pipeline: refusedRun, workflow: refused, steps: [] }}
/>
<!-- killed mid-step: the last step has a start and no end, so neither the log header nor
     the rail invents a duration for it -->
<Story
	name="Cancelled"
	args={{ pipeline: killed, workflow: killed.workflows[0], steps: cancelledWorkflowLog }}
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
<!-- log growing on a live run: the rail keeps shimmering on the active step while the
     viewport stays put through a rail jump, unmoved by the new lines still arriving.
     the steps go through the template, because args are a snapshot: storybook reads
     them once per story and never sees the feed move -->
<Story
	name="Live tail"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		status: "streaming" as const
	}}
>
	{#snippet template(args)}
		<WorkflowView {...args} steps={live.steps} />
	{/snippet}
</Story>
