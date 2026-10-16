<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SpindleSheets from "#lib/components/home/SpindleSheets.svelte";

	const { Story } = defineMeta({
		title: "Home/SpindleSheets",
		component: SpindleSheets,
		tags: ["autodocs"]
	});
</script>

<Story name="On canvas" asChild>
	<div class="rounded-3xl bg-background-canvas p-xl">
		<SpindleSheets />
	</div>
</Story>
