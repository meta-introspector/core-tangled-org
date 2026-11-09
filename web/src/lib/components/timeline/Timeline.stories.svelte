<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import { feed } from "#lib/components/timeline/samples.ts";
	import Timeline from "#lib/components/timeline/Timeline.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";

	const { Story } = defineMeta({
		title: "Timeline/Timeline",
		component: Timeline,
		tags: ["autodocs"],
		args: { feed }
	});
</script>

<Story name="Default" parameters={{ auth: true }}>
	{#snippet template(args)}
		<Timeline {...args} />
	{/snippet}
</Story>

<Story
	name="Empty"
	args={{ feed: [], emptyMessage: "No activity to show." }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("No activity to show.")).toBeInTheDocument();
	}}
/>

<Story name="Loading">
	{#snippet template()}
		<Skeleton loading>
			<Timeline {feed} />
		</Skeleton>
	{/snippet}
</Story>
