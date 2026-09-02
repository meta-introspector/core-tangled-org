<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineCard from "$lib/components/repo/pipelines/PipelineCard.svelte";
	import { pipelines } from "$fixtures/pipelines";

	const [running, mixed, passed, waiting, timedOut, cancelled] = pipelines;

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineCard",
		component: PipelineCard,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			pipeline: passed
		}
	});
</script>

<Story name="Passed" />
<Story name="Running" args={{ pipeline: running }} />
<Story name="Mixed" args={{ pipeline: mixed }} />
<Story
	name="Fork pull request"
	args={{
		pipeline: mixed,
		forkLabels: Promise.resolve({ "did:plc:mockfork": "oppi.li/core" })
	}}
/>
<Story
	name="Fork label pending"
	args={{ pipeline: mixed, forkLabels: new Promise<Record<string, string>>(() => {}) }}
/>
<Story name="Timed out" args={{ pipeline: timedOut }} />
<Story name="Cancelled" args={{ pipeline: cancelled }} />
<Story name="Waiting" args={{ pipeline: waiting }} />
<Story name="Plain" args={{ border: false, shadow: false, background: false }} />
