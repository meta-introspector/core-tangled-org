<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SectionHeader from "#lib/components/home/SectionHeader.svelte";
	import Sticker from "#lib/components/home/Sticker.svelte";

	const { Story } = defineMeta({
		title: "Home/SectionHeader",
		component: SectionHeader,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" asChild>
	<SectionHeader title="Everything a forge should be." subtitle="A few things it never was.">
		{#snippet stickers()}
			<Sticker tone="deep" rotate={-6}>What's</Sticker>
			<Sticker tone="soft" rotate={4} round class="z-10 -mx-1.5">in</Sticker>
			<Sticker tone="accent" rotate={-3}>the box</Sticker>
		{/snippet}
	</SectionHeader>
</Story>
