<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import PipelineCard from "#lib/components/repo/pipelines/PipelineCard.svelte";
	import { pipelines } from "#fixtures/pipelines.ts";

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
		forkLabels: Promise.resolve({ "did:plc:mockfork": "alice.tngl.sh/core" })
	}}
	play={async ({ canvas }) => {
		await expect(await canvas.findByRole("link", { name: "Open PR" })).toHaveAttribute(
			"href",
			"/tangled.org/core/pulls/42"
		);
		await expect(canvas.getByText("master")).toBeVisible();
	}}
/>
<Story
	name="Fork label pending"
	args={{ pipeline: mixed, forkLabels: new Promise<Record<string, string>>(() => {}) }}
/>
<Story name="Timed out" args={{ pipeline: timedOut }} />
<Story name="Cancelled" args={{ pipeline: cancelled }} />
<Story name="Waiting" args={{ pipeline: waiting }} />
<Story name="Plain" args={{ border: false, background: false }} />
