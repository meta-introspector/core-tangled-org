<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MarketingHome from "#lib/components/home/MarketingHome.svelte";

	const { Story } = defineMeta({
		title: "Home/MarketingHome",
		component: MarketingHome,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
