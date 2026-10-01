<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SnesCartridge from "$lib/components/home/electronics/SnesCartridge.svelte";

	const { Story } = defineMeta({
		title: "Home/Electronics/SnesCartridge",
		component: SnesCartridge,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<div class="aspect-square max-w-narrow">
		<SnesCartridge />
	</div>
</Story>
