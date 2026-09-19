<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Hovercard from "$lib/components/ui/Hovercard.svelte";
	import Button from "$lib/components/ui/Button.svelte";

	// generic hover-triggered card. the trigger goes in the default slot, the card body
	// in the `content` snippet; `onOpen` fires when it opens (lazy-load content there).
	const { Story } = defineMeta({
		title: "UI/Hovercard",
		component: Hovercard,
		tags: ["autodocs"]
	});
</script>

{#snippet card()}
	<div class="w-64 p-sm">
		<p class="font-semibold">Rich content</p>
		<p class="typography-paragraph-regular text-foreground-subtle">
			Any markup can live in the card — it stays open while you move the pointer into it.
		</p>
	</div>
{/snippet}

<!-- hover the trigger; the card hangs below and flips up near the viewport edge -->
<Story name="Default" asChild>
	<div class="flex justify-center p-24">
		<Hovercard content={card}>
			<Button>Hover me</Button>
		</Hovercard>
	</div>
</Story>

<!-- opens instantly, no hover delay -->
<Story name="No delay" asChild>
	<div class="flex justify-center p-24">
		<Hovercard content={card} openDelay={0}>
			<Button>Instant</Button>
		</Hovercard>
	</div>
</Story>

<!-- disabled skips the card without changing the markup around the trigger -->
<Story name="Disabled" asChild>
	<div class="flex justify-center p-24">
		<Hovercard content={card} disabled>
			<Button>No card</Button>
		</Hovercard>
	</div>
</Story>
