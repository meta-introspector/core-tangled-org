<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import VouchCard from "#lib/components/landing/features/VouchCard.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/VouchCard",
		component: VouchCard,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
