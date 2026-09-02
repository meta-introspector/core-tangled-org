<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import { feed } from "$fixtures/timeline";
	import Timeline from "$lib/components/timeline/Timeline.svelte";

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

<Story name="Skeleton fixture" args={{ feed }}>
	{#snippet template(args)}
		<div
			class="mx-auto flex w-full max-w-[1920px] flex-col md:grid md:grid-cols-[minmax(0,25rem)_minmax(0,37.5rem)_minmax(0,25rem)] md:items-start md:justify-center"
		>
			<div class="hidden md:block"></div>
			<div class="md:col-start-2 md:mx-auto md:w-full md:max-w-150">
				<Timeline {...args} />
			</div>
			<div class="hidden md:block"></div>
		</div>
	{/snippet}
</Story>
