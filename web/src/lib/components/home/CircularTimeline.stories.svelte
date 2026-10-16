<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import CircularTimeline from "#lib/components/home/CircularTimeline.svelte";
	import { timelineFeed } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/CircularTimeline",
		component: CircularTimeline,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" },
		args: { feed: timelineFeed, class: "relative h-svh" }
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const links = [...canvasElement.querySelectorAll("a")];
		await expect(links.length).toBeGreaterThan(0);
		await expect(links.every((a) => a.getAttribute("href")?.startsWith("/did:"))).toBe(true);
	}}
/>

<Story name="Few events" args={{ feed: timelineFeed.slice(0, 3) }} />

<Story
	name="Stars only"
	args={{
		feed: timelineFeed.filter(
			({ event }) => event.$type === "org.tangled.feed.getTimeline#starEvent"
		)
	}}
/>

<Story name="Empty" args={{ feed: [] }} />
