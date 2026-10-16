<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FeatureStack from "#lib/components/home/FeatureStack.svelte";

	const { Story } = defineMeta({
		title: "Home/FeatureStack",
		component: FeatureStack,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
