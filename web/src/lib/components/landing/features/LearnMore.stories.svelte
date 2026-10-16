<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import LearnMore from "#lib/components/landing/features/LearnMore.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/LearnMore",
		component: LearnMore,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" },
		args: { href: "https://blog.tangled.org/stacking/" }
	});
</script>

<Story name="Default" />
<Story name="Custom label" args={{ href: "https://docs.tangled.org", label: "Read the docs" }} />
