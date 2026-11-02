<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";

	const { Story } = defineMeta({
		title: "UI/ColorBall",
		component: ColorBall,
		tags: ["autodocs"],
		argTypes: {
			size: {
				control: { type: "inline-radio" },
				options: ["small", "regular", "large"]
			}
		},
		args: {
			color: "#3178c6",
			size: "small"
		}
	});
</script>

<Story name="Default" />
<Story name="Regular" args={{ size: "regular" }} />
<Story name="Large" args={{ size: "large" }} />
<Story name="Rust" args={{ color: "#dea584", size: "large" }} />
