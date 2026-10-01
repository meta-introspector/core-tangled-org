<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PiCartridge from "$lib/components/home/electronics/PiCartridge.svelte";

	const { Story } = defineMeta({
		title: "Home/Electronics/PiCartridge",
		component: PiCartridge,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<div class="aspect-square max-w-narrow">
		<PiCartridge />
	</div>
</Story>
