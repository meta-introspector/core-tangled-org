<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import WorkflowLogs from "./WorkflowLogs.svelte";
	import { longWorkflowLog, runningWorkflowLog, workflowLog } from "./mock";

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

<Story name="Default" />
<!-- active step timer ticks while setup step stays folded -->
<Story name="Streaming" args={{ steps: runningWorkflowLog, status: "streaming" }} />
<!-- the socket dropped while streaming, and it tries to reconnect -->
<Story name="Reconnecting" args={{ steps: workflowLog, status: "connecting" }} />
<!-- no frames received yet -->
<Story name="Waiting" args={{ steps: [], status: "connecting" }} />
<!-- finished run with no output -->
<Story name="Empty" args={{ steps: [], status: "done" }} />
<Story name="Stream error" args={{ status: "done", error: "workflow not found" }} />
<!-- 4k lines virtualized -->
<Story name="Long" args={{ steps: longWorkflowLog }} />
