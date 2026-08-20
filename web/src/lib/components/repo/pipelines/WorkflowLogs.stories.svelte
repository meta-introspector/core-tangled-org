<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import WorkflowLogs from "./WorkflowLogs.svelte";
	import {
		createLogTail,
		longWorkflowLog,
		runningWorkflowLog,
		workflowLog
	} from "$fixtures/pipelines";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowLogs",
		component: WorkflowLogs,
		tags: ["autodocs"],
		args: {
			steps: workflowLog,
			status: "done" as const
		}
	});
</script>

<script lang="ts">
	import type { LogStep } from "./logs";

	// the tail stories need a log that actually grows, because the whole point is
	// what the viewport does between two frames. one feed each, or whichever story
	// you open second starts on an exhausted tail
	const feed = (every = 250, frames = 1) => {
		const tail = createLogTail();
		let steps = $state<LogStep[]>(tail.advance());
		$effect(() => {
			const timer = setInterval(() => {
				let next = steps;
				for (let i = 0; i < frames; i++) next = tail.advance();
				steps = next;
				if (tail.exhausted()) clearInterval(timer);
			}, every);
			return () => clearInterval(timer);
		});
		return {
			get steps() {
				return steps;
			}
		};
	};

	const live = feed();
	const replayed = feed();
	// the app flushes once a frame, so a busy step lands several lines a tick
	const burst = feed(60, 2);
</script>

<Story name="Default" />
<!-- active step timer ticks while setup step stays folded -->
<Story name="Streaming" args={{ steps: runningWorkflowLog, status: "streaming" }} />
<!-- socket dropped mid-stream and attempting reconnect -->
<Story name="Reconnecting" args={{ steps: workflowLog, status: "connecting" }} />
<!-- no frames received yet -->
<Story name="Waiting" args={{ steps: [], status: "connecting" }} />
<!-- finished run with no output -->
<Story name="Empty" args={{ steps: [], status: "done" }} />
<Story name="Stream error" args={{ status: "done", error: "workflow not found" }} />
<!-- 4k lines virtualized -->
<Story name="Long" args={{ steps: longWorkflowLog }} />
<!-- a growing log on a live run: opens on the tail and keeps following it until
     you scroll or select, then hands the viewport over and offers the way back.
     the steps go through the template, because args are a snapshot: storybook
     reads them once per story and never sees the feed move -->
<Story name="Live tail" args={{ status: "streaming", live: true }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={live.steps} />
	{/snippet}
</Story>
<!-- the same growing log on a finished run: opens at the first step and stays put -->
<Story name="Replayed tail" args={{ status: "streaming" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={replayed.steps} />
	{/snippet}
</Story>
<!-- lines landing every frame, the way a busy step really arrives: scrolling away
     still has to take the viewport on the first try -->
<Story name="Bursting tail" args={{ status: "streaming", live: true }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={burst.steps} />
	{/snippet}
</Story>
