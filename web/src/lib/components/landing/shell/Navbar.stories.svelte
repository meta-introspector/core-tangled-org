<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Navbar from "#lib/components/landing/shell/Navbar.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Shell/Navbar",
		component: Navbar,
		tags: ["autodocs"],
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
