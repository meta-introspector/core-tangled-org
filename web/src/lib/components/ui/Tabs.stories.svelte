<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, waitFor } from "storybook/test";
	import Tabs from "#lib/components/ui/Tabs.svelte";
	import BookMarked from "$icon/book-marked";
	import Star from "$icon/star";
	import SquareChartGantt from "$icon/square-chart-gantt";

	const tabs = [
		{ id: "overview", label: "Overview", icon: SquareChartGantt, href: "#" },
		{ id: "repos", label: "Repositories", icon: BookMarked, count: 12, href: "#" },
		{ id: "starred", label: "Starred", icon: Star, count: 3, href: "#" }
	];

	const plainTabs = [
		{ id: "open", label: "Open", count: 4, href: "#" },
		{ id: "closed", label: "Closed", count: 28, href: "#" }
	];

	// counts arrive with streamed repo data, so tabs hold their space
	const streamingTabs = [
		{ id: "open", label: "Open", count: new Promise<number>(() => {}), href: "#" },
		{ id: "closed", label: "Closed", count: Promise.resolve(28), href: "#" }
	];

	const { Story } = defineMeta({
		title: "UI/Tabs",
		component: Tabs,
		tags: ["autodocs"],
		args: {
			tabs,
			active: "overview"
		}
	});
</script>

{#snippet vertical(args: ComponentProps<typeof Tabs>)}
	<div class="flex h-80 w-44 items-stretch">
		<Tabs {...args} />
	</div>
{/snippet}

<Story name="Default" />
<Story name="Second active" args={{ active: "repos" }} />
<Story name="Without icons" args={{ tabs: plainTabs, active: "open" }} />
<Story
	name="Streaming counts"
	args={{ tabs: streamingTabs, active: "open" }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("28")).toBeVisible();
		const open = canvas.getByRole("link", { name: "Open" });
		await waitFor(() => expect(open.querySelector("[aria-busy='true']")).toBeVisible());
		const closed = canvas.getByRole("link", { name: /^Closed/ });
		await expect(open.offsetHeight).toBe(closed.offsetHeight);
		await expect(canvas.getByRole("navigation").getBoundingClientRect().height).toBe(
			closed.offsetHeight
		);
	}}
/>
<!-- the vertical variant is the settings sidebar shape: it stretches to its container
     rather than hugging its items -->
<Story name="Vertical" args={{ vertical: true }} template={vertical} />

<Story
	name="Vertical second active"
	args={{ vertical: true, active: "repos" }}
	template={vertical}
/>
