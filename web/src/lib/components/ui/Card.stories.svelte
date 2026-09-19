<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Card from "$lib/components/ui/Card.svelte";

	const { Story } = defineMeta({
		title: "UI/Card",
		component: Card,
		tags: ["autodocs"],
		argTypes: {
			border: { control: "boolean" },
			background: { control: "boolean" },
			padding: { control: { type: "select" }, options: ["regular", "small", "none"] }
		},
		args: {
			border: true,
			background: true,
			padding: "regular"
		}
	});
</script>

<!-- Card content comes through its `children` snippet, provided here as Story slot content. -->
<Story name="Default">Card content</Story>
<Story name="Plain" args={{ border: false, background: false, padding: "none" }}>
	Borderless, background-less
</Story>

<Story name="Variants">
	<div class="flex flex-col gap-md">
		<Card border background>Bordered (profile / settings)</Card>
		<Card border={false} background={false} padding="none">Plain (timeline)</Card>
	</div>
</Story>
