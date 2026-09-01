<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { feed } from "$fixtures/timeline";
	import Timeline from "./Timeline.svelte";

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

<Story name="Empty" args={{ feed: [], emptyMessage: "Nothing here yet." }} />

<Story name="Skeleton fixture" args={{ feed }} />
