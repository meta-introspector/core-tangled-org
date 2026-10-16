<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { sample, type Pt } from "#lib/components/landing/thread/geometry.ts";
	import Ribbon from "#lib/components/landing/thread/Ribbon.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	// a stretch of thread through a few points; slide `drawn` to draw it on like the page does
	const POINTS: Pt[] = [
		[20, 40],
		[140, 20],
		[260, 120],
		[380, 60],
		[500, 160]
	];
	const line = sample(POINTS, 1.5);

	const { Story } = defineMeta({
		title: "Landing/Visuals/Ribbon",
		component: Ribbon,
		tags: ["autodocs"],
		decorators: [frame()],
		argTypes: {
			drawn: { control: { type: "range", min: 0, max: Math.ceil(line.total) } },
			width: { control: { type: "range", min: 1, max: 12, step: 0.5 } }
		},
		args: { line, drawn: line.total, width: 3, seed: 3, fadeIn: 0 }
	});
</script>

{#snippet svg(args: ComponentProps<typeof Ribbon>)}
	<svg
		viewBox="0 0 520 180"
		width="520"
		height="180"
		style="display: block; margin-inline: auto; overflow: visible"
	>
		<Ribbon {...args} />
	</svg>
{/snippet}

<Story name="Drawn" template={svg} />
<Story name="Half drawn" args={{ drawn: line.total / 2 }} template={svg} />
<Story name="Fade in" args={{ fadeIn: 120 }} template={svg} />
