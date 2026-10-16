<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Hackable from "#lib/components/landing/hackable/Hackable.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/Hackable",
		component: Hackable,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
