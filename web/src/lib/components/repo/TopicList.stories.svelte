<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import TopicList from "#lib/components/repo/TopicList.svelte";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "userEvent">;

	const manyTopics = Array.from({ length: 20 }, (_, i) => `topic-${i + 1}`);

	const topicsExpand = async ({ canvas, userEvent }: PlayContext) => {
		const summary = await canvas.findByText(/^\+\d+ more$/, { selector: "summary" });
		const details = summary.closest("details")!;
		await expect(details.open).toBe(false);
		await userEvent.click(summary);
		await expect(details.open).toBe(true);
	};

	const { Story } = defineMeta({
		title: "Repo/TopicList",
		component: TopicList,
		tags: ["autodocs"]
	});
</script>

<Story name="No topics" args={{ topics: [] }} />

<Story name="Fits on one line" asChild>
	<div class="w-96">
		<TopicList topics={["atproto", "git", "svelte"]} />
	</div>
</Story>

<Story name="Truncated, click to expand" asChild play={topicsExpand}>
	<div class="w-64">
		<TopicList topics={manyTopics} />
	</div>
</Story>
