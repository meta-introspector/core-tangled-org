<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Sticker from "#lib/components/home/Sticker.svelte";

	const { Story } = defineMeta({
		title: "Home/Sticker",
		component: Sticker,
		tags: ["autodocs"]
	});
</script>

<Story name="Tones" asChild>
	<div class="flex items-center gap-md p-xl">
		<Sticker tone="deep" rotate={-6}>deep</Sticker>
		<Sticker tone="soft" rotate={4}>soft</Sticker>
		<Sticker tone="accent" rotate={-3}>accent</Sticker>
		<Sticker tone="paper" rotate={2}>paper</Sticker>
	</div>
</Story>

<Story name="Round" asChild>
	<div class="p-xl">
		<Sticker tone="soft" round rotate={6}>in</Sticker>
	</div>
</Story>
