<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Plus from "$icon/plus";
	import Button from "./Button.svelte";
	import Tooltip from "./Tooltip.svelte";

	const { Story } = defineMeta({
		title: "UI/Tooltip",
		component: Tooltip,
		tags: ["autodocs"]
	});
</script>

<!-- Hover or tab to the trigger in the canvas. `open` is internal state unless you bind it.
	The bubble is a popover in the top layer, so the stories use large padding to keep it
	off the edge of the canvas. -->

{#snippet richContent()}
	<span class="font-medium">Sign the commit</span>
	<span class="block text-foreground-on-emphasis/70">
		Requires a key registered on your account.
	</span>
{/snippet}

<Story name="Default" asChild>
	<div class="flex justify-center p-16">
		<Tooltip content="Add to library">
			<Button>Hover me</Button>
		</Tooltip>
	</div>
</Story>

<!-- `side` picks the preferred edge. The bubble still flips to the opposite edge when the
	preferred side would overflow the viewport. -->
<Story name="Sides" asChild>
	<div class="flex justify-center gap-2 p-16">
		{#each ["left", "top", "bottom", "right"] as const as side (side)}
			<Tooltip {side} content={side}>
				<Button>{side}</Button>
			</Tooltip>
		{/each}
	</div>
</Story>

<Story name="Icon button" asChild>
	<div class="flex justify-center p-16">
		<Tooltip content="New issue">
			<Button icon={Plus} aria-label="New issue" class="px-2" />
		</Tooltip>
	</div>
</Story>

<Story name="Rich content" asChild>
	<div class="flex justify-center p-16">
		<Tooltip content={richContent}>
			<Button>Signed commits</Button>
		</Tooltip>
	</div>
</Story>

<!-- After any tooltip opens, a move to a neighboring trigger opens the next tooltip
	immediately. The delay value does not apply in this case. -->
<Story name="No delay" asChild>
	<div class="flex justify-center gap-2 p-16">
		<Tooltip content="Opens immediately" delay={0}>
			<Button>No delay</Button>
		</Tooltip>
		<Tooltip content="Waits 700ms" delay={700}>
			<Button>Slow</Button>
		</Tooltip>
	</div>
</Story>

<!-- the arrow points at the edge where the bubble actually lands, so it stays correct even
	when the bubble must flip away from the preferred side. -->
<Story name="No arrow" asChild>
	<div class="flex justify-center p-16">
		<Tooltip content="No pointer" arrow={false}>
			<Button>No arrow</Button>
		</Tooltip>
	</div>
</Story>

<!-- `disabled` deactivates the tooltip, and the markup around the trigger stays the same. -->
<Story name="Disabled" asChild>
	<div class="flex justify-center p-16">
		<Tooltip content="You will not see this" disabled>
			<Button>No tooltip</Button>
		</Tooltip>
	</div>
</Story>
