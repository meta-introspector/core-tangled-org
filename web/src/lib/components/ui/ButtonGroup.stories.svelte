<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Button from "./Button.svelte";
	import ButtonGroup, { segmentProps } from "./ButtonGroup.svelte";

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

<!-- the button group's content comes through the `children` snippet, which the Story component supplies here as slot content. -->
<Story name="Joined">
	<ButtonGroup>
		<Button>Button</Button>
		<Button>Button</Button>
		<Button>Button</Button>
	</ButtonGroup>
</Story>

<Story name="Spaced" args={{ spaced: true }}>
	<ButtonGroup spaced>
		<Button>Button</Button>
		<Button>Button</Button>
		<Button>Button</Button>
	</ButtonGroup>
</Story>

<Story name="Comparison">
	<div class="flex flex-col gap-4">
		<ButtonGroup spaced>
			<Button>Button</Button>
			<Button>Button</Button>
			<Button>Button</Button>
		</ButtonGroup>
		<ButtonGroup>
			<Button>Button</Button>
			<Button>Button</Button>
			<Button>Button</Button>
		</ButtonGroup>
	</div>
</Story>

<!--
	the tab and segment-switcher pattern (Open/Closed issue filters, Write/Preview editor tabs)
	works like this. the selected segment gets the `default` variant plus insetShadow. unselected
	segments get the `ghost` variant. do not use the plain `default` variant on an unselected
	segment: it reads as the hovered state.
-->
<Story name="Tab Switcher">
	<div class="flex flex-col items-start gap-4">
		<ButtonGroup>
			<Button {...segmentProps(true)}>Open</Button>
			<Button {...segmentProps(false)}>Closed</Button>
		</ButtonGroup>
		<!-- the selected segment sits in the middle. if you hover either neighbor, it must not
		     remove the border on the edge they share. when you change the group's layering,
		     check this layout -->
		<ButtonGroup>
			<Button {...segmentProps(false)}>All</Button>
			<Button {...segmentProps(true)}>Push</Button>
			<Button {...segmentProps(false)}>Pull request</Button>
		</ButtonGroup>
	</div>
</Story>
