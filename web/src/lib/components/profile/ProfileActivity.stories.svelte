<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import ProfileActivity from "$lib/components/profile/ProfileActivity.svelte";
	import type { ProfileActivityData } from "$lib/components/profile/types";

	const core = {
		repoDid: "did:plc:core",
		ownerHandle: "tangled.org",
		name: "core"
	};
	const activity: ProfileActivityData = {
		months: [
			{
				monthsAgo: 0,
				commits: 12,
				repos: [
					{ ...core, forked: false },
					{
						repoDid: "did:plc:fork",
						ownerHandle: "dawn.tngl.sh",
						name: "core-fork",
						forked: true
					}
				],
				issues: [
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.issue/3mopenissue",
						rkey: "3mopenissue",
						title: "Render profile activity",
						state: "open",
						repo: core
					},
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.issue/3mclosedissue",
						rkey: "3mclosedissue",
						title: "Remove the activity placeholder",
						state: "closed",
						repo: core
					}
				],
				pulls: [
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.pull/3mopenpull",
						rkey: "3mopenpull",
						title: "Add activity stories",
						state: "open",
						repo: core
					},
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.pull/3mmergedpull",
						rkey: "3mmergedpull",
						title: "Add the activity view",
						state: "merged",
						repo: core
					},
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.pull/3mclosedpull",
						rkey: "3mclosedpull",
						title: "Try an alternate layout",
						state: "closed",
						repo: core
					}
				]
			},
			{
				monthsAgo: 1,
				commits: 1,
				repos: [],
				issues: [],
				pulls: []
			},
			{
				monthsAgo: 4,
				commits: 0,
				repos: [
					{
						repoDid: "did:plc:older",
						ownerHandle: "dawn.tngl.sh",
						name: "older-project",
						forked: false
					}
				],
				issues: [],
				pulls: []
			}
		],
		truncated: false
	};
	const { Story } = defineMeta({
		title: "Profile/ProfileActivity",
		component: ProfileActivity,
		tags: ["autodocs"],
		args: { activity }
	});
</script>

<Story
	name="Multi-month activity"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.getByText("Committed 12 commits")).toBeVisible();
		expect(canvas.getByText("Committed 1 commit")).toBeVisible();
		expect(canvas.getAllByText("1 open")).toHaveLength(2);
		expect(canvas.getAllByText("1 closed")).toHaveLength(2);
		expect(canvas.getByText("1 merged")).toBeVisible();
		await userEvent.click(canvas.getByText("Created 2 repositories"));
		expect(canvas.getByRole("link", { name: "dawn.tngl.sh/core-fork" })).toHaveAttribute(
			"href",
			"/dawn.tngl.sh/core-fork"
		);
		await userEvent.click(canvas.getByText("Created 2 issues"));
		expect(canvas.getByRole("link", { name: "Render profile activity" })).toHaveAttribute(
			"href",
			"/tangled.org/core/issues/at://did:plc:dawn/sh.tangled.repo.issue/3mopenissue"
		);
		await userEvent.click(canvas.getByText("Created 3 pull requests"));
		expect(canvas.getByRole("link", { name: "Add the activity view" })).toHaveAttribute(
			"href",
			"/tangled.org/core/pulls/at://did:plc:dawn/sh.tangled.repo.pull/3mmergedpull/latest"
		);
	}}
/>

<Story
	name="Empty"
	args={{ activity: { months: [], truncated: false } }}
	play={({ canvasElement }) => {
		expect(
			within(canvasElement).getByText("This user does not have any activity yet.")
		).toBeVisible();
	}}
/>

<Story
	name="Truncated"
	args={{ activity: { ...activity, truncated: true } }}
	play={({ canvasElement }) => {
		expect(within(canvasElement).getByText("Some older activity is not shown.")).toBeVisible();
	}}
/>
