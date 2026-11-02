<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Button from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";

	const { Story } = defineMeta({
		title: "UI/ButtonGroup",
		component: ButtonGroup,
		tags: ["autodocs"],
		argTypes: {
			spaced: { control: "boolean" }
		},
		args: {
			spaced: false
		}
	});
</script>

<!-- ButtonGroup content comes through its `children` snippet, provided here as Story slot content. -->
<Story name="Joined">
	<Button>Button</Button>
	<Button>Button</Button>
	<Button>Button</Button>
</Story>

<Story name="Spaced" args={{ spaced: true }}>
	<Button>Button</Button>
	<Button>Button</Button>
	<Button>Button</Button>
</Story>

<Story name="Vertical" args={{ direction: "vertical" }}>
	<Button>Button</Button>
	<Button>Button</Button>
</Story>
