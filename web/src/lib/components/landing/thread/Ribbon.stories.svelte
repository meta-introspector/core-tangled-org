<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect } from "storybook/test";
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
	const long = sample(
		[
			[10, 20],
			[810, 20]
		],
		1.5
	);

	const fadesEvenly = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
		const svg = canvasElement.querySelector<SVGSVGElement>(`svg[viewBox="0 0 820 40"]`)!;
		const image = new Image();
		image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(svg))}`;
		await image.decode();
		const canvas = document.createElement("canvas");
		canvas.width = 820;
		canvas.height = 40;
		const ctx = canvas.getContext("2d")!;
		ctx.drawImage(image, 0, 0);
		const alpha = Array.from(
			ctx.getImageData(360, 20, 100, 1).data.filter((_, i) => i % 4 === 3)
		);
		await expect(alpha[0]).toBe(255);
		for (let i = 1; i < alpha.length; i++) {
			await expect(alpha[i]).toBeLessThanOrEqual(alpha[i - 1] + 2);
		}
	};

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

{#snippet wide(args: ComponentProps<typeof Ribbon>)}
	<svg viewBox="0 0 820 40" width="820" height="40" style="display: block">
		<Ribbon {...args} />
	</svg>
{/snippet}

<Story name="Drawn" template={svg} />
<Story name="Half drawn" args={{ drawn: line.total / 2 }} template={svg} />
<Story name="Fade in" args={{ fadeIn: 120 }} template={svg} />
<Story
	name="Tail across pieces"
	args={{ line: long, drawn: 460, tail: 120 }}
	template={wide}
	play={fadesEvenly}
/>
