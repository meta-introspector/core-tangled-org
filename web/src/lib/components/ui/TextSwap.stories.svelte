<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TextSwap from "$lib/components/ui/TextSwap.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	const { Story } = defineMeta({
		title: "UI/TextSwap",
		component: TextSwap,
		tags: ["autodocs"],
		args: { value: "Changes" }
	});
</script>

<script lang="ts">
	let toggled = $state(true);
	let slow = $state(true);
</script>

<Story name="Default">
	{#snippet template(args)}
		<Card padding="small" class="w-64">
			<TextSwap {...args} />
		</Card>
	{/snippet}
</Story>

<Story name="Interactive">
	{#snippet template()}
		<Card padding="small" class="flex w-64 items-center justify-between">
			<TextSwap value={toggled ? "Changes" : "Commits"} />
			<Button onclick={() => (toggled = !toggled)}>Swap</Button>
		</Card>
	{/snippet}
</Story>

<Story name="Monospace ids">
	{#snippet template()}
		<Card padding="small" class="flex w-64 items-center justify-between">
			<TextSwap
				value={toggled ? "zsuskuln" : "d4e5f6a7"}
				class="typography-monospace-regular text-foreground-muted"
			/>
			<Button onclick={() => (toggled = !toggled)}>Swap</Button>
		</Card>
	{/snippet}
</Story>

<Story name="Retuned">
	{#snippet template()}
		<div style="--text-swap-dur: 400ms; --text-swap-translate-y: 10px; --text-swap-blur: 5px">
			<Card padding="small" class="flex w-64 items-center justify-between">
				<TextSwap value={slow ? "Processing…" : "Done"} />
				<Button onclick={() => (slow = !slow)}>Swap</Button>
			</Card>
		</div>
	{/snippet}
</Story>
