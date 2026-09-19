<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ChevronRight from "$icon/chevron-right";
	import GitFork from "$icon/git-fork";
	import Star from "$icon/star";
	import Button from "$lib/components/ui/Button.svelte";

	const { Story } = defineMeta({
		title: "UI/Button",
		component: Button,
		tags: ["autodocs"],
		argTypes: {
			variant: {
				control: { type: "select" },
				options: ["default", "primary", "ghost", "danger", "success", "warning"]
			},
			size: {
				control: { type: "inline-radio" },
				options: ["small", "regular", "large"]
			},
			iconSide: {
				control: { type: "inline-radio" },
				options: ["left", "right"]
			},
			insetShadow: { control: "boolean" },
			disabled: { control: "boolean" },
			loading: { control: "boolean" }
		},
		args: {
			variant: "default",
			size: "regular",
			iconSide: "left",
			insetShadow: false,
			disabled: false,
			loading: false
		}
	});
</script>

<!-- Button content comes through its `children` snippet, provided here as Story slot content. -->
<Story name="Default">Button</Story>
<Story name="Primary" args={{ variant: "primary" }}>Save</Story>
<Story name="Ghost" args={{ variant: "ghost" }}>Cancel</Story>
<Story name="Danger" args={{ variant: "danger" }}>Delete</Story>
<Story name="Success" args={{ variant: "success" }}>Confirm</Story>
<Story name="Warning" args={{ variant: "warning" }}>Careful</Story>
<Story name="Loading" args={{ variant: "primary", loading: true }}>Saving</Story>
<Story name="Disabled" args={{ disabled: true }}>Button</Story>
<Story name="Link" args={{ href: "/" }}>Go home</Story>

<Story name="Inset shadow" asChild>
	<div class="flex items-center gap-sm">
		<Button insetShadow>Button</Button>
		<Button variant="primary" insetShadow>Save</Button>
	</div>
</Story>

<Story name="Sizes" asChild>
	<div class="flex items-center gap-sm">
		<Button size="mini">Mini</Button>
		<Button size="small">Small</Button>
		<Button size="regular">Regular</Button>
		<Button size="large">Large</Button>
	</div>
</Story>

<Story name="With icon" args={{ icon: Star }}>Star</Story>
<Story name="Icon right" args={{ icon: ChevronRight, iconSide: "right" }}>Next</Story>
<Story name="Icon only" args={{ icon: Star, "aria-label": "Star" }} />

<!-- the icon rides the same gap and scales with the size variant. -->
<Story name="Icon sizes" asChild>
	<div class="flex items-center gap-sm">
		<Button size="mini" icon={Star}>Mini</Button>
		<Button size="small" icon={Star}>Small</Button>
		<Button size="regular" icon={Star}>Regular</Button>
		<Button size="large" icon={Star}>Large</Button>
	</div>
</Story>

<!-- press these: the icon and label sink together while the button box stays put. -->
<Story name="Icons with inset shadow" asChild>
	<div class="flex items-center gap-sm">
		<Button insetShadow icon={Star}>Star</Button>
		<Button variant="primary" insetShadow icon={GitFork}>Fork</Button>
		<Button insetShadow icon={ChevronRight} iconSide="right">Next</Button>
		<Button insetShadow icon={Star} aria-label="Star" />
	</div>
</Story>
