<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import Plus from "$icon/plus";
	import Button from "#lib/components/ui/Button.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	const { Story } = defineMeta({
		title: "UI/Tooltip",
		component: Tooltip,
		tags: ["autodocs"]
	});
</script>

<!-- Hover or tab to the trigger in the canvas — `open`
	is internal state unless you bind it. The stories pad generously because the bubble is
	a popover in the top layer and would otherwise sit over the canvas edge. -->

{#snippet richContent()}
	<span class="font-medium">Sign the commit</span>
	<span class="block text-foreground-on-emphasis/70">
		Requires a key registered on your account.
	</span>
{/snippet}

<Story name="Default" asChild>
	<div class="flex justify-center p-5xl">
		<Tooltip content="Add to library">
			<Button>Hover me</Button>
		</Tooltip>
	</div>
</Story>

<!-- `side` picks the preferred edge; the bubble still flips to the opposite one when the
	preferred side would overflow the viewport. -->
<Story name="Sides" asChild>
	<div class="flex justify-center gap-xs p-5xl">
		{#each ["left", "top", "bottom", "right"] as const as side (side)}
			<Tooltip {side} content={side}>
				<Button>{side}</Button>
			</Tooltip>
		{/each}
	</div>
</Story>

<Story name="Icon button" asChild>
	<div class="flex justify-center p-5xl">
		<Tooltip content="New issue">
			<Button icon={Plus} aria-label="New issue" class="px-xs" />
		</Tooltip>
	</div>
</Story>

<Story name="Rich content" asChild>
	<div class="flex justify-center p-5xl">
		<Tooltip content={richContent}>
			<Button>Signed commits</Button>
		</Tooltip>
	</div>
</Story>

<!-- Note that once any tooltip has been shown,
	moving to a neighbouring trigger opens instantly regardless of delay. -->
<Story name="No delay" asChild>
	<div class="flex justify-center gap-xs p-5xl">
		<Tooltip content="Opens immediately" delay={0}>
			<Button>No delay</Button>
		</Tooltip>
		<Tooltip content="Waits 700ms" delay={700}>
			<Button>Slow</Button>
		</Tooltip>
	</div>
</Story>

<!-- the arrow points at whichever edge the bubble actually landed on, so it stays correct
	even when the preferred side had to flip. -->
<Story name="No arrow" asChild>
	<div class="flex justify-center p-5xl">
		<Tooltip content="No pointer" arrow={false}>
			<Button>No arrow</Button>
		</Tooltip>
	</div>
</Story>

<!-- `disabled` skips the tooltip without changing the markup around the trigger -->
<Story name="Disabled" asChild>
	<div class="flex justify-center p-5xl">
		<Tooltip content="You will not see this" disabled>
			<Button>No tooltip</Button>
		</Tooltip>
	</div>
</Story>

<Story
	name="Arrow centred"
	asChild
	play={async ({ canvasElement }) => {
		const trigger = within(canvasElement).getByRole("button", { name: "Add" });
		await userEvent.hover(trigger);
		const bubble = document.getElementById(trigger.getAttribute("aria-describedby")!)!;
		const centre = trigger.getBoundingClientRect().left + trigger.offsetWidth / 2;
		const arrow = () =>
			Number.parseFloat(getComputedStyle(bubble).width) / 2 +
			Number.parseFloat(
				bubble
					.querySelector<HTMLElement>(".tooltip-arrow")!
					.style.getPropertyValue("--tooltip-arrow")
			);
		await waitFor(() =>
			expect(Math.abs(bubble.getBoundingClientRect().left + arrow() - centre)).toBeLessThan(
				0.5
			)
		);

		const layoutLeft = bubble.getBoundingClientRect().left;
		bubble.style.transition = "none";
		bubble.style.scale = "0.5";
		window.dispatchEvent(new Event("resize"));
		await waitFor(() => expect(Math.abs(layoutLeft + arrow() - centre)).toBeLessThan(0.5));
		bubble.style.removeProperty("scale");
		bubble.style.removeProperty("transition");
	}}
>
	<div class="flex justify-center p-5xl">
		<Tooltip content="A label much wider than its trigger">
			<Button variant="ghost" size="mini" icon={Plus} aria-label="Add" />
		</Tooltip>
	</div>
</Story>

<Story
	name="Group"
	asChild
	play={async ({ canvasElement }) => {
		const [first, second] = within(canvasElement).getAllByRole("button");
		await userEvent.hover(first);
		const bubbleOf = (trigger: HTMLElement) =>
			document.getElementById(trigger.getAttribute("aria-describedby")!)!;
		await waitFor(() => expect(bubbleOf(first).matches(":popover-open")).toBe(true));
		await userEvent.hover(second);
		await waitFor(() => expect(bubbleOf(second).matches(":popover-open")).toBe(true));
		expect(bubbleOf(first).matches(":popover-open")).toBe(false);
		expect(getComputedStyle(bubbleOf(first)).display).toBe("none");
	}}
>
	<div class="flex justify-center gap-px p-5xl">
		{#each ["Svelte", "TypeScript", "CSS", "Shell"] as label (label)}
			<Tooltip content={label} delay={0} group>
				<Button>{label}</Button>
			</Tooltip>
		{/each}
	</div>
</Story>
