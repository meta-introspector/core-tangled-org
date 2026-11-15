<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import {
		bounds,
		polyline,
		ribbon,
		type Line,
		type Pt,
		type RibbonOptions
	} from "#lib/components/landing/thread/geometry.ts";

	/**
	 * One stretch of thread, drawn on to `drawn` px along its length. The brush outline
	 * (geometry.ts) is masked by a stroke along its centreline, cut off at the drawn length,
	 * so it draws on like a pen without re-tracing the outline every frame. The cut is the
	 * path itself, not a dash: WebKit (iOS Safari) dashes a page-long run of short segments
	 * wrong, and the whole line shows. Renders a <g>: place it inside an <svg>.
	 */
	interface Props extends RibbonOptions {
		line: Line;
		drawn: number;
		/** Fade the first this-many px in from nothing (the hero's top thread enters so). */
		fadeIn?: number;
		tail?: number;
	}

	let { line, drawn, fadeIn = 0, tail = 0, ...brush }: Props = $props();

	const STEPS = 12;
	const CHUNK = 400;

	const uid = $props.id();
	const outline = $derived(ribbon(line, brush));
	const centre = $derived(polyline(line));
	const chunks = $derived(
		Array.from({ length: Math.ceil(line.total / CHUNK) }, (_, k) => {
			const from = k * CHUNK;
			const to = Math.min(line.total, from + CHUNK);
			const pts = line.pts.filter((_, i) => line.len[i] >= from - 8 && line.len[i] <= to + 8);
			return { k, from, to, d: outline(from, to), box: bounds(pts, 8) };
		})
	);
	const t = $derived(Math.max(0, Math.min(tail, line.total - drawn)));
	const shown = $derived(
		drawn > 0.5
			? chunks
					.filter((c) => c.from < drawn)
					.map((c) => ({ ...c, stroke: centre(c.from, Math.min(c.to, drawn)) }))
			: []
	);
	const solid = $derived(t > 0 ? shown.filter((c) => c.to <= drawn - t) : shown);
	const tailed = $derived(t > 0 ? shown.filter((c) => c.to > drawn - t) : []);
	const box = $derived(
		bounds(
			tailed.flatMap(({ box: b }): Pt[] => [
				[b.x, b.y],
				[b.x + b.width, b.y + b.height]
			])
		)
	);
	const fading = $derived(
		tailed.length
			? Array.from({ length: STEPS }, (_, i) => ({
					d: centre(drawn - t, drawn - (t * i) / STEPS),
					shade: (i + 1) / STEPS
				}))
			: []
	);
	const fade = $derived.by(() => {
		if (!fadeIn || line.pts.length < 2) return null;
		const i = line.len.findIndex((l) => l >= fadeIn);
		return { from: line.pts[0], to: line.pts[i < 0 ? line.pts.length - 1 : i] };
	});
	// The pen's width: the brush plus its fray, so the mask never shaves the edge.
	const pen = $derived((brush.width ?? 1.8) * 2 + 2);
</script>

<g>
	<defs>
		{#each shown as c (c.k)}
			<mask
				id="{uid}-mask-{c.k}"
				maskUnits="userSpaceOnUse"
				x={c.box.x}
				y={c.box.y}
				width={c.box.width}
				height={c.box.height}
			>
				<path
					d={c.stroke}
					fill="none"
					stroke="white"
					stroke-width={pen}
					stroke-linecap="round"
					stroke-linejoin="round"
				/>
			</mask>
		{/each}
		{#if tailed.length}
			<mask
				id="{uid}-tail"
				maskUnits="userSpaceOnUse"
				x={box.x}
				y={box.y}
				width={box.width}
				height={box.height}
			>
				<rect x={box.x} y={box.y} width={box.width} height={box.height} fill="white" />
				{#each fading as s, i (i)}
					<path
						d={s.d}
						fill="none"
						stroke="hsl(0 0% {s.shade * 100}%)"
						stroke-width={pen}
						stroke-linecap="round"
						stroke-linejoin="round"
					/>
				{/each}
			</mask>
		{/if}
		{#if fade}
			<linearGradient
				id="{uid}-fade"
				gradientUnits="userSpaceOnUse"
				x1={fade.from[0]}
				y1={fade.from[1]}
				x2={fade.to[0]}
				y2={fade.to[1]}
			>
				<stop offset="0" stop-color="var(--thread)" stop-opacity="0" />
				<stop offset="1" stop-color="var(--thread)" />
			</linearGradient>
		{/if}
	</defs>
	{#snippet chunk(c: (typeof shown)[number])}
		<path
			d={c.d}
			mask="url(#{uid}-mask-{c.k})"
			style:fill={fade ? `url(#${uid}-fade)` : "var(--thread)"}
		/>
	{/snippet}
	{#each solid as c (c.k)}
		{@render chunk(c)}
	{/each}
	{#if tailed.length}
		<g mask="url(#{uid}-tail)">
			{#each tailed as c (c.k)}
				{@render chunk(c)}
			{/each}
		</g>
	{/if}
</g>
