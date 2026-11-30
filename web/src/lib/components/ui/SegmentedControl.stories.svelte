<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Issue from "$icon/issue";
	import IssueClosed from "$icon/issue-closed";
	import Grid from "$icon/grid";
	import ListIcon from "$icon/list";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";

	const { Story } = defineMeta({
		title: "UI/SegmentedControl",
		component: SegmentedControl,
		tags: ["autodocs"]
	});
</script>

<script lang="ts">
	let filter = $state("push");
	let ticketState = $state("open");
	let layout = $state("cards");
	let size = $state("small");
</script>

<Story name="Default" asChild>
	<SegmentedControl bind:value={filter} label="Trigger">
		<Segment value="all">All</Segment>
		<Segment value="push">Push</Segment>
		<Segment value="pull_request">Pull request</Segment>
	</SegmentedControl>
</Story>

<Story name="Icons" asChild>
	<SegmentedControl bind:value={ticketState} label="State">
		<Segment value="open" icon={Issue}>Open</Segment>
		<Segment value="closed" icon={IssueClosed}>Closed</Segment>
	</SegmentedControl>
</Story>

<Story name="Collapsible" asChild>
	<SegmentedControl bind:value={ticketState} label="State">
		<Segment value="open" collapsible icon={Issue}>Open</Segment>
		<Segment value="closed" collapsible icon={IssueClosed}>Closed</Segment>
	</SegmentedControl>
</Story>

<Story name="Icon only" asChild>
	<SegmentedControl bind:value={layout} label="Layout">
		<Segment value="cards" size="small" icon={Grid} aria-label="Cards view" />
		<Segment value="list" size="small" icon={ListIcon} aria-label="List view" />
	</SegmentedControl>
</Story>

<Story name="Full width" asChild>
	<SegmentedControl bind:value={size} label="Size" class="flex w-80">
		<Segment value="small" class="flex-1">Small</Segment>
		<Segment value="regular" class="flex-1">Regular</Segment>
		<Segment value="large" class="flex-1">Large</Segment>
	</SegmentedControl>
</Story>
