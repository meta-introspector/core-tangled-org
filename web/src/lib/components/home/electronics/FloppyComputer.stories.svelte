<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FloppyComputer from "$lib/components/home/electronics/FloppyComputer.svelte";

	const { Story } = defineMeta({
		title: "Home/Electronics/FloppyComputer",
		component: FloppyComputer,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<div class="aspect-square max-w-narrow">
		<FloppyComputer />
	</div>
</Story>
