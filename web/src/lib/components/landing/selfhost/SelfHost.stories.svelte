<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SelfHost from "#lib/components/landing/selfhost/SelfHost.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/SelfHost",
		component: SelfHost,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
