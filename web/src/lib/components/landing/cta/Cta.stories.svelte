<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Cta from "#lib/components/landing/cta/Cta.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/Cta",
		component: Cta,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
