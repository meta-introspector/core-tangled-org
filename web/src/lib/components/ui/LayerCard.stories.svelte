<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import LayerCardSecondary from "#lib/components/ui/LayerCardSecondary.svelte";

	const { Story } = defineMeta({
		title: "UI/LayerCard",
		component: LayerCard,
		tags: ["autodocs"]
	});
</script>

<Story name="Layered" asChild>
	<LayerCard class="max-w-sm">
		<LayerCardSecondary>Next steps</LayerCardSecondary>
		<LayerCardPrimary>Get started with Tangled</LayerCardPrimary>
	</LayerCard>
</Story>

<Story name="Stacked primaries" asChild>
	<LayerCard class="max-w-sm">
		<LayerCardPrimary>Profile</LayerCardPrimary>
		<LayerCardPrimary>Activity</LayerCardPrimary>
	</LayerCard>
</Story>

<Story name="With content" asChild>
	<LayerCard class="max-w-sm">
		<LayerCardSecondary>Getting started</LayerCardSecondary>
		<LayerCardPrimary class="flex flex-col gap-2xs">
			<p class="font-medium text-foreground-default">Quick start guide</p>
			<p class="typography-paragraph-small text-foreground-muted">
				Follow the steps to push your first repository.
			</p>
		</LayerCardPrimary>
	</LayerCard>
</Story>
