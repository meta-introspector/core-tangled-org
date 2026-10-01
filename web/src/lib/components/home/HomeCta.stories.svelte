<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import HomeCta from "$lib/components/home/HomeCta.svelte";

	const { Story } = defineMeta({
		title: "Home/HomeCta",
		component: HomeCta,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
