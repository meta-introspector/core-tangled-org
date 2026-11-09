<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import PipelineCard from "#lib/components/repo/pipelines/PipelineCard.svelte";
	import { pipelines } from "#fixtures/pipelines.ts";

	const [running, mixed, passed, waiting, timedOut, cancelled] = pipelines;

	// the spindle sends no source branch for a push to an open pull
	const noSource = {
		...mixed,
		trigger: {
			kind: "pull_request" as const,
			targetRef: "master",
			sourceLabel: "",
			pullPath: "/tangled.org/core/pulls/42"
		}
	};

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
<Story
	name="Pull request without a source branch"
	args={{ pipeline: noSource }}
	play={async ({ canvas }) => {
		const target = canvas.getByText("master");
		await expect(target).toBeVisible();
		// the target ends the title, no arrow pointing at nothing after it
		await expect(target.nextElementSibling).toBeNull();
		await expect(canvas.getByRole("link", { name: noSource.sha.slice(0, 8) })).toBeVisible();
	}}
/>
<Story name="Timed out" args={{ pipeline: timedOut }} />
<Story name="Cancelled" args={{ pipeline: cancelled }} />
<Story name="Waiting" args={{ pipeline: waiting }} />
<Story name="Plain" args={{ border: false, background: false }} />
