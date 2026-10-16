<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import GlobeCard from "#lib/components/landing/features/GlobeCard.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/GlobeCard",
		component: GlobeCard,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
