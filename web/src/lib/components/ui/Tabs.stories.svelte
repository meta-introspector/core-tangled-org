<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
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

<script lang="ts">
	let view = $state("overview");
</script>

<Story name="Default" />
<Story
	name="Local views"
	asChild
	play={async ({ canvas }) => {
		const first = canvas.getByRole("radio", { name: "Overview" });
		first.focus();
		await userEvent.keyboard("{ArrowRight}");
		await expect(canvas.getByRole("radio", { name: "Repositories" })).toBeChecked();
		await expect(canvas.getByText("Showing repos")).toBeVisible();
	}}
>
	<Tabs
		active={view}
		label="Preview page"
		tabs={tabs.map(({ id, label, icon }) => ({ id, label, icon, select: () => (view = id) }))}
	/>
	<p>Showing {view}</p>
</Story>
<Story name="SecondActive" args={{ active: "repos" }} />
<Story name="WithoutIcons" args={{ tabs: plainTabs, active: "open" }} />
<Story
	name="StreamingCounts"
	args={{ tabs: streamingTabs, active: "open" }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("28")).toBeVisible();
		const open = canvas.getByRole("link", { name: "Open" });
		await waitFor(() => expect(open.querySelector(".bone-pulse")).toBeVisible());
		const closed = canvas.getByRole("link", { name: /^Closed/ });
		await expect(open.offsetHeight).toBe(closed.offsetHeight);
		await expect(canvas.getByRole("navigation").getBoundingClientRect().height).toBe(
			closed.offsetHeight
		);
	}}
/>
<!-- the vertical variant is the settings sidebar shape: it stretches to its container
     rather than hugging its items -->
<Story name="Vertical" args={{ vertical: true }}>
	{#snippet template(args)}
		<div class="flex h-80 w-44 items-stretch">
			<Tabs {...args} />
		</div>
	{/snippet}
</Story>

<Story name="VerticalSecondActive" args={{ vertical: true, active: "repos" }}>
	{#snippet template(args)}
		<div class="flex h-80 w-44 items-stretch">
			<Tabs {...args} />
		</div>
	{/snippet}
</Story>
