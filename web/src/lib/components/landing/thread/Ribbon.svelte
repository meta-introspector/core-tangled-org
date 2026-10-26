<script lang="ts">
	import {
		bounds,
		polyline,
		ribbon,
		type Line,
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

	const uid = $props.id();
	const outline = $derived(ribbon(line, brush));
	const centre = $derived(polyline(line));
	const d = $derived(centre(drawn));
	const strokes = $derived.by(() => {
		const t = Math.min(tail, line.total - drawn);
		if (t <= 0) return [{ d, shade: 1 }];
		return Array.from({ length: STEPS }, (_, i) => ({
			d: centre(drawn - (t * i) / STEPS),
			shade: (i + 1) / STEPS
		}));
	});
	const box = $derived(bounds(line.pts, 8));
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
		<mask
			id="{uid}-mask"
			maskUnits="userSpaceOnUse"
			x={box.x}
			y={box.y}
			width={box.width}
			height={box.height}
		>
			{#if drawn > 0}
				{#each strokes as s, i (i)}
					<path
						d={s.d}
						fill="none"
						stroke="hsl(0 0% {s.shade * 100}%)"
						stroke-width={pen}
						stroke-linecap="round"
						stroke-linejoin="round"
					/>
				{/each}
			{/if}
		</mask>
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
	{#if drawn > 0.5}
		<path
			d={outline}
			mask="url(#{uid}-mask)"
			style:fill={fade ? `url(#${uid}-fade)` : "var(--thread)"}
		/>
	{/if}
</g>
