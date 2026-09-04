<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import OverviewTab from "$lib/components/profile/tabs/OverviewTab.svelte";
	import type { ProfileActivityData, RepoCardData } from "$lib/components/profile/types";
	const pinned: RepoCardData[] = Array.from({ length: 6 }, (_, index) => ({
		name: `pinned-${index}`,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "dawn.tngl.sh",
		description: "A representative pinned repository description.",
		createdAt: "2026-08-19T12:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index
	}));
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const activity: ProfileActivityData = {
		months: [
			{
				monthsAgo: 0,
				commits: 12,
				repos: [
					{
						repoDid: "did:plc:new-repo",
						ownerHandle: "dawn.tngl.sh",
						name: "new-repo",
						forked: false
					}
				],
				issues: [
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.issue/3mabcissue",
						rkey: "3mabcissue",
						title: "Render profile activity",
						state: "open",
						repo: {
							repoDid: "did:plc:core",
							ownerHandle: "tangled.org",
							name: "core"
						}
					}
				],
				pulls: [
					{
						uri: "at://did:plc:dawn/sh.tangled.repo.pull/3mabcpull",
						rkey: "3mabcpull",
						title: "Add the activity view",
						state: "merged",
						repo: {
							repoDid: "did:plc:core",
							ownerHandle: "tangled.org",
							name: "core"
						}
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
				monthsAgo: 3,
				commits: 4,
				repos: [
					{
						repoDid: "did:plc:older-repo",
						ownerHandle: "dawn.tngl.sh",
						name: "older-repo",
						forked: true
					}
				],
				issues: [],
				pulls: []
			}
		],
		truncated: false
	};
	const { Story } = defineMeta({
		title: "Profile/OverviewTab",
		component: OverviewTab,
		tags: ["autodocs"],
		args: { pinned, activity, handle: "wren.tngl.sh" }
	});
</script>

<Story
	name="Skeleton fixture"
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "dawn.tngl.sh/pinned-0" })).toBeVisible();
	}}
/>

<Story
	name="Own profile"
	args={{ handle: "dawn.tngl.sh" }}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "pinned-0" })).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "dawn.tngl.sh/pinned-0" })).toBeNull();
	}}
/>

<Story
	name="Activity integration"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.getByText("Committed 12 commits")).toBeVisible();
		await userEvent.click(canvas.getByText("Created 1 issue"));
		await userEvent.click(canvas.getByText("Created 1 pull request"));
		expect(canvas.getByRole("link", { name: "Render profile activity" })).toHaveAttribute(
			"href",
			"/tangled.org/core/issues/at://did:plc:dawn/sh.tangled.repo.issue/3mabcissue"
		);
		expect(canvas.getByRole("link", { name: "Add the activity view" })).toHaveAttribute(
			"href",
			"/tangled.org/core/pulls/at://did:plc:dawn/sh.tangled.repo.pull/3mabcpull/latest"
		);
	}}
/>
