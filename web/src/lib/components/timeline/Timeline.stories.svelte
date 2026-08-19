<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import { feed } from "./mock";
	import Timeline from "./Timeline.svelte";

	const { Story } = defineMeta({
		title: "Timeline/Timeline",
		component: Timeline,
		tags: ["autodocs"],
		args: { feed }
	});
</script>

<Story name="Default">
	{#snippet template(args)}
		<MockAuthProvider>
			<Timeline {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story name="Empty" args={{ feed: [], emptyMessage: "Nothing here yet." }} />
