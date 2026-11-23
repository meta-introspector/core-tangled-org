<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import { pipelines } from "#fixtures/pipelines.ts";

	const [running, mixed, passed, waiting, timedOut, cancelled] = pipelines;

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineWorkflows",
		component: PipelineWorkflows,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			pipeline: running
		}
	});
</script>

<Story name="Count" />
<Story name="Count waiting" args={{ pipeline: waiting }} />

<Story name="Plain" args={{ plain: true }} />
<Story name="Plain waiting" args={{ plain: true, pipeline: waiting }} />
<Story name="Plain symbol" args={{ plain: true, variant: "symbol", summary: "long" }} />

<Story name="Symbol" args={{ variant: "symbol" }} />
<Story name="Symbol long" args={{ variant: "symbol", summary: "long" }} />
<Story name="Symbol mixed" args={{ variant: "symbol", pipeline: mixed, summary: "long" }} />
<Story name="Symbol passed" args={{ variant: "symbol", pipeline: passed }} />
<Story name="Symbol timed out" args={{ variant: "symbol", pipeline: timedOut, summary: "long" }} />
<Story name="Symbol cancelled" args={{ variant: "symbol", pipeline: cancelled }} />
<Story name="Symbol waiting" args={{ variant: "symbol", pipeline: waiting }} />
