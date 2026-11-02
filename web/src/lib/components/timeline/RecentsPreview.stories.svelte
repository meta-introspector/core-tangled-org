<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentsPreview from "#lib/components/timeline/RecentsPreview.svelte";
	import { recents as items } from "#lib/components/timeline/samples.ts";

	const { Story } = defineMeta({
		title: "Timeline/RecentsPreview",
		component: RecentsPreview,
		tags: ["autodocs"],
		args: { items }
	});
</script>

<Story name="Default" />

<Story name="Empty" args={{ items: [] }} />

<Story name="Loading" args={{ items: new Promise(() => {}) }} />
