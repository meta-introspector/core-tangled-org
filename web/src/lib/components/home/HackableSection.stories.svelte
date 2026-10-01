<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import HackableSection from "$lib/components/home/HackableSection.svelte";

	const { Story } = defineMeta({
		title: "Home/HackableSection",
		component: HackableSection,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
