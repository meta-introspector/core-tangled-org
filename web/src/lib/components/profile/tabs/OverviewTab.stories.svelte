<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import { pinned, activity } from "#lib/components/profile/tabs/OverviewTab.samples.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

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
		await expect(canvas.getByRole("link", { name: "alice.tngl.sh/pinned-0" })).toBeVisible();
	}}
/>

<Story
	name="Own profile"
	args={{ handle: "alice.tngl.sh" }}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "pinned-0" })).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "alice.tngl.sh/pinned-0" })).toBeNull();
	}}
/>

<Story
	name="Activity integration"
	play={async ({ canvasElement }) => {
		const current = (metric: string) =>
			canvasElement.querySelector(`[data-metric="${metric}"][data-month="5"]`);
		await expect(current("commits")).toHaveTextContent("523 commits");
		await expect(current("repos")).toHaveTextContent("1 new repository");
		await expect(current("issues")).toHaveTextContent("3 issues");
		await expect(current("pulls")).toHaveTextContent("14 pull requests");
	}}
/>
