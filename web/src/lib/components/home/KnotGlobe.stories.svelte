<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import KnotGlobe from "#lib/components/home/KnotGlobe.svelte";
	import { knotPins } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/KnotGlobe",
		component: KnotGlobe,
		tags: ["autodocs"],
		args: { pins: knotPins }
	});
</script>

<Story name="Default" />
<Story name="Small" args={{ size: 280 }} />
<Story name="No pins" args={{ pins: [] }} />
