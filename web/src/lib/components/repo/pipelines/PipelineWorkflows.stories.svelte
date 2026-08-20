<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineWorkflows from "./PipelineWorkflows.svelte";
	import { pipelines } from "$fixtures/pipelines";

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

<!-- the card's trigger: how many workflows, and how many have settled -->
<Story name="Count" />
<Story name="Count waiting" args={{ pipeline: waiting }} />

<!-- the same tally as a bare link, for a row that must align with plain text -->
<Story name="Link" args={{ link: true }} />
<Story name="Link waiting" args={{ link: true, pipeline: waiting }} />
<Story name="Link symbol" args={{ link: true, variant: "symbol", summary: "long" }} />

<!-- the appview's pipelineSymbol: a status ring sized for a commit or PR header -->
<Story name="Symbol" args={{ variant: "symbol" }} />
<Story name="Symbol long" args={{ variant: "symbol", summary: "long" }} />
<Story name="Symbol mixed" args={{ variant: "symbol", pipeline: mixed, summary: "long" }} />
<Story name="Symbol passed" args={{ variant: "symbol", pipeline: passed }} />
<Story name="Symbol timed out" args={{ variant: "symbol", pipeline: timedOut, summary: "long" }} />
<Story name="Symbol cancelled" args={{ variant: "symbol", pipeline: cancelled }} />
<Story name="Symbol waiting" args={{ variant: "symbol", pipeline: waiting }} />
