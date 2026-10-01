<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SelfHostSection from "$lib/components/home/SelfHostSection.svelte";

	const { Story } = defineMeta({
		title: "Home/SelfHostSection",
		component: SelfHostSection,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
