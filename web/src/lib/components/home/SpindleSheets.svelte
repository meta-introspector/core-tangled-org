<script lang="ts">
	import { play } from "cuelume";
	import { backOut, cubicIn } from "svelte/easing";
	import { prefersReducedMotion } from "svelte/motion";
	import { SvelteMap } from "svelte/reactivity";
	import Check from "$icon/check";
	import LoaderCircle from "$icon/loader-circle";
	import X from "$icon/x";
	import {
		arched,
		project,
		rounded,
		sketch,
		span,
		type Pt3
	} from "#lib/components/home/electronics/iso.ts";
	import { Loop } from "#lib/motion/loop.svelte.ts";

	interface Props {
		class?: string;
	}

	let { class: className = "" }: Props = $props();

	const VIEW = { width: 680, height: 735, cx: 340, cy: 530 };
	const DEVICE = { width: 504, height: 650 };
	const HOST = { half: 152, depth: 60, r: 22 };
	const SHEET = { thick: 5, r: 10, margin: 8 };
	const HEIGHTS = [236, 180, 272, 206, 158, 250, 192, 224, 172, 262];
	const JOB = { arrival: 0.5, life: 3.5, rise: 0.35, sink: 0.3, finish: 0.74 };
	const PIPE = { r: 4, ball: 6, speed: 170, run: 1000 };
	const PACE = 0.5;
	const STILL = 3.82;
	const BADGE = { r: 9, inset: 20, pop: 0.2, minHeight: 40 };
	const SHADES = { pipe: 18, ball: 55, side: 18, top: 9, edge: 40, face: 22 };

	const shade = (amount: number) =>
		`color-mix(in srgb, var(--color-foreground-subtle) calc(${amount}% * var(--shade)), var(--shade-base))`;

	const uid = $props.id();
	const { at, polygon, extrude } = sketch(VIEW.cx, VIEW.cy, 1);

	const PIPE_Z = HOST.depth / 2;
	const START = -HOST.half + SHEET.margin + SHEET.thick;
	const END = HOST.half - SHEET.margin - SHEET.thick;
	const BALL_RADIUS = PIPE.ball * Math.sqrt(1.5);
	const [faceU, faceV] = project(0, -1, 0);

	const pick = (list: number[], k: number) =>
		list[((k % list.length) + list.length) % list.length]!;

	const host = extrude(
		"top",
		rounded(span(-HOST.half, -HOST.half, HOST.half, HOST.half), HOST.r, 6),
		0,
		HOST.depth
	);

	const pipe = (x0: number, x1: number) => {
		const ring = (x: number, a: number): Pt3 => [
			x,
			PIPE.r * Math.cos(a),
			PIPE_Z + PIPE.r * Math.sin(a)
		];
		const turn = x1 > x0 ? 0 : Math.PI;
		const arc = Array.from({ length: 13 }, (_, k) =>
			ring(x0, turn - Math.PI / 4 + (k / 12) * Math.PI)
		);
		return polygon([...arc, ring(x1, turn + (3 * Math.PI) / 4), ring(x1, turn - Math.PI / 4)]);
	};
	const inPipe = pipe(-HOST.half, -HOST.half - PIPE.run * 2);
	const outPipe = pipe(HOST.half, HOST.half + PIPE.run * 2);

	const mouth = (() => {
		const [cx, cy] = at(HOST.half, 0, PIPE_Z);
		const reach = 2000;
		const [u, v] = [faceU * reach, 0.5 * reach];
		return `M${cx - v} ${cy + u} L${cx - v + u} ${cy + u + v} L${cx + v + u} ${cy - u + v} L${cx + v} ${cy - u} Z`;
	})();

	let svg = $state<SVGSVGElement>();
	const loop = new Loop(() => svg, { start: STILL / PACE, threshold: 0.5 });
	const now = $derived(loop.time * PACE);

	const failures = new SvelteMap<number, number>();

	const fail = (k: number, running: boolean) => {
		if (!running || failures.has(k)) return;
		for (const old of failures.keys())
			if (old < k - 2 * (JOB.life / JOB.arrival)) failures.delete(old);
		failures.set(k, now);
		play("warning", { theme: "press" });
	};

	const growth = (age: number) =>
		age < JOB.rise
			? backOut(age / JOB.rise)
			: age > JOB.life - JOB.sink
				? 1 - cubicIn((age - (JOB.life - JOB.sink)) / JOB.sink)
				: 1;

	const sheets = $derived.by(() => {
		const out = [];
		const newest = Math.floor(now / JOB.arrival);
		const oldest = Math.floor((now - JOB.life) / JOB.arrival);
		for (let k = newest; k >= oldest; k--) {
			const age = now - k * JOB.arrival;
			if (age < 0 || age > JOB.life) continue;
			const progress = age / JOB.life;
			const height = pick(HEIGHTS, k) * growth(age);
			if (height < 1) continue;
			const x = START + progress * (END - START);
			const y1 = HOST.half - SHEET.margin;
			const top = HOST.depth + height;
			const r = Math.min(SHEET.r, height / 2, y1);
			const failedAt = failures.get(k);
			const state =
				failedAt !== undefined ? "failed" : progress >= JOB.finish ? "done" : "running";
			const ended =
				failedAt !== undefined ? now - failedAt : (progress - JOB.finish) * JOB.life;
			out.push({
				k,
				state,
				shape: extrude(
					"side",
					arched(span(-y1, HOST.depth, y1, top), r),
					x - SHEET.thick,
					x
				),
				badge:
					height > BADGE.minHeight
						? at(x, y1 - BADGE.inset, top - BADGE.inset)
						: undefined,
				pop: state === "running" ? 0 : backOut(Math.min(1, ended / BADGE.pop))
			});
		}
		return out;
	});

	const incoming = $derived.by(() => {
		if (prefersReducedMotion.current) return [];
		const out: { k: number; x: number }[] = [];
		for (
			let k = Math.floor(now / JOB.arrival) + 1;
			(k * JOB.arrival - now) * PIPE.speed < PIPE.run;
			k++
		)
			out.push({ k, x: -HOST.half - (k * JOB.arrival - now) * PIPE.speed });
		return out;
	});

	const outgoing = $derived.by(() => {
		if (prefersReducedMotion.current) return [];
		const out: { k: number; x: number }[] = [];
		const edge = HOST.half - BALL_RADIUS;
		const oldest = Math.floor((now - JOB.life - PIPE.run / PIPE.speed) / JOB.arrival);
		for (let k = Math.floor(now / JOB.arrival); k >= oldest; k--) {
			const x = edge + (now - k * JOB.arrival - JOB.life) * PIPE.speed;
			if (x >= edge && x <= PIPE.run) out.push({ k, x });
		}
		return out;
	});
</script>

{#snippet ball(x: number)}
	{@const [cx, cy] = at(x, 0, PIPE_Z)}
	<circle {cx} {cy} r={BALL_RADIUS} style:fill={shade(SHADES.ball)} />
{/snippet}

<svg
	bind:this={svg}
	viewBox="0 0 {VIEW.width} {VIEW.height}"
	class="size-full overflow-visible stroke-foreground-subtle [--shade-base:var(--color-background-default)] [--shade:0] dark:[--shade-base:var(--color-background-canvas)] dark:[--shade:1] {className}"
	style:--fit-w="calc(100% * {VIEW.width} / {DEVICE.width})"
	style:--fit-h="calc(100% * {VIEW.height} / {DEVICE.height})"
	stroke-width="1.25"
	stroke-linejoin="round"
	role="img"
	aria-label="A microVM host fed by an input pipe: each arriving job pops up a sheet, a microVM running it, which rides forward as its spinner turns to a green check, or a red cross if it is clicked, then sinks back and leaves down an output pipe"
>
	<defs>
		<clipPath id="{uid}-mouth">
			<path d={mouth} />
		</clipPath>
	</defs>

	<path d={inPipe} style:fill={shade(SHADES.pipe)} />
	{#each incoming as { k, x } (k)}
		{@render ball(x)}
	{/each}

	<path d={host.fill} style:fill={shade(SHADES.side)} stroke="none" />
	<path d={host.top} style:fill={shade(SHADES.top)} />
	<path d={host.side} fill="none" />

	{#each sheets as sheet (sheet.k)}
		<g role="presentation" onpointerdown={() => fail(sheet.k, sheet.state === "running")}>
			<path d={sheet.shape.fill} style:fill={shade(SHADES.edge)} stroke="none" />
			<path d={sheet.shape.top} style:fill={shade(SHADES.face)} />
			<path d={sheet.shape.side} fill="none" />
		</g>
		{#if sheet.badge}
			{@const [ex, ey] = sheet.badge}
			<g
				transform="matrix({faceU} {faceV} 0 1 {ex} {ey})"
				class="pointer-events-none"
				stroke="none"
			>
				{#if sheet.state === "running"}
					<g
						class="origin-center animate-spin text-foreground-muted transform-fill motion-reduce:animate-none"
					>
						<LoaderCircle x={-9} y={-9} width={18} height={18} />
					</g>
				{:else if sheet.state === "failed"}
					<g transform="scale({sheet.pop})">
						<circle r={BADGE.r} class="fill-background-danger-subtle" />
						<X
							x={-5.5}
							y={-5.5}
							width={11}
							height={11}
							class="text-foreground-danger"
						/>
					</g>
				{:else}
					<g transform="scale({sheet.pop})">
						<circle r={BADGE.r} class="fill-background-success-subtle" />
						<Check
							x={-6}
							y={-6}
							width={12}
							height={12}
							class="text-foreground-success"
						/>
					</g>
				{/if}
			</g>
		{/if}
	{/each}

	<path d={outPipe} style:fill={shade(SHADES.pipe)} />
	<g clip-path="url(#{uid}-mouth)">
		{#each outgoing as { k, x } (k)}
			{@render ball(x)}
		{/each}
	</g>
</svg>
