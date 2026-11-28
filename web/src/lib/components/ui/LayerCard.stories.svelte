<script module lang="ts">
	import { expect } from "storybook/test";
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

<Story
	name="Layered"
	asChild
	play={({ canvasElement }) => {
		const card = canvasElement.querySelector<HTMLElement>(".tngl-card")!;
		const primary = card.lastElementChild!;
		try {
			for (const [radius, outer] of [
				["1px", "5px"],
				["0.0rem", "0px"]
			]) {
				card.style.setProperty("--radius-md", radius);
				expect(getComputedStyle(card).borderTopLeftRadius).toBe(outer);
				expect(getComputedStyle(primary).borderTopLeftRadius).toBe(
					radius === "1px" ? "1px" : "0px"
				);
			}
		} finally {
			card.style.removeProperty("--radius-md");
		}
	}}
>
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
