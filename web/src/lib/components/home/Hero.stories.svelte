<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Hero from "#lib/components/home/Hero.svelte";

	const { Story } = defineMeta({
		title: "Home/Hero",
		component: Hero,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
