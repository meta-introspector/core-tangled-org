<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ArrowRight from "$icon/arrow-right";
	import ArrowUpRight from "$icon/arrow-up-right";
	import Link from "#lib/components/ui/Link.svelte";

	const { Story } = defineMeta({
		title: "UI/Link",
		component: Link,
		tags: ["autodocs"],
		argTypes: {
			variant: {
				control: { type: "select" },
				options: ["default", "success", "warning", "danger"]
			},
			size: {
				control: { type: "inline-radio" },
				options: ["regular", "small"]
			},
			disabled: { control: "boolean" }
		},
		args: {
			variant: "default",
			size: "regular",
			disabled: false
		}
	});
</script>

<Story name="Default">Link</Story>
<Story name="Success" args={{ variant: "success" }}>Confirmed</Story>
<Story name="Warning" args={{ variant: "warning" }}>Careful</Story>
<Story name="Danger" args={{ variant: "danger" }}>Delete</Story>
<Story name="Small" args={{ size: "small" }}>Small link</Story>
<Story name="Disabled" args={{ disabled: true }}>Link</Story>

<Story name="Icon left" args={{ iconLeft: ArrowUpRight }}>Open in new tab</Story>
<Story name="Icon right" args={{ iconRight: ArrowRight }}>Continue</Story>

<Story name="Href" args={{ href: "/" }}>Go home</Story>
