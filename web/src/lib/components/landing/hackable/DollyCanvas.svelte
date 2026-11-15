<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { prefersReducedMotion } from "svelte/motion";
	import RotateCcw from "$icon/rotate-ccw";
	import Corners from "#lib/components/landing/hackable/Corners.svelte";
	import {
		DOLLY,
		across,
		parsePath,
		smooth,
		toPath,
		type Contour,
		type Point
	} from "#lib/components/landing/hackable/dolly.ts";
	import Button from "#lib/components/ui/Button.svelte";

	/*
	 * dolly.svg open in a vector editor: the mark's outline over a grid, its
	 * anchors as squares. Drag an anchor to move it with its handles; pick one to show
	 * its handles, and drag those to bend the curves (a smooth node keeps its handles in
	 * line). Reset eases it back.
	 *
	 * The canvas fills whatever box it is given: square on mobile, the cards' height
	 * beside them.
	 */

	interface Props {
		class?: string;
	}

	let { class: className = "" }: Props = $props();

	/** The dolly's drawing is 32 units square; the canvas keeps PAD units clear around it. */
	const ART = 32;
	const PAD = 3;
	const MAJOR = 8;
	const ANCHOR = 7;
	const HANDLE = 3;
	/** Generous, so a finger finds a point. */
	const HIT = 11;
	/** How long the reset takes to ease back (ms). */
	const SETTLE = 450;

	type Part = "anchor" | "in" | "out";

	interface Target {
		c: number;
		n: number;
		part: Part;
	}

	let contours = $state(parsePath(DOLLY));
	const d = $derived(toPath(contours));
	let edited = $state(false);

	let width = $state(456);
	let height = $state(456);
	const unit = $derived(Math.min(width, height) / (ART + PAD * 2));
	const ox = $derived((width - ART * unit) / 2);
	const oy = $derived((height - ART * unit) / 2);
	const sx = (x: number) => ox + x * unit;
	const sy = (y: number) => oy + y * unit;

	let svg = $state<SVGSVGElement>();
	let hovered = $state<Target | null>(null);
	let drag = $state<(Target & { smooth: boolean; length: number }) | null>(null);
	let selected = $state<{ c: number; n: number } | null>(null);
	const picked = $derived(selected && contours[selected.c]?.[selected.n]);
	const active = $derived(drag ?? hovered);
	const same = (a: Target | null, b: Target) =>
		!!a && a.c === b.c && a.n === b.n && a.part === b.part;

	/** The pointer in art units, held to the canvas. */
	const local = (event: PointerEvent): Point => {
		const matrix = svg?.getScreenCTM()?.inverse();
		if (!matrix) return { x: 0, y: 0 };
		const p = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix);
		const clamp = (v: number, size: number, o: number) =>
			(Math.max(0, Math.min(size, v)) - o) / unit;
		return { x: clamp(p.x, width, ox), y: clamp(p.y, height, oy) };
	};

	const grab = (target: Target) => (event: PointerEvent) => {
		if (event.button !== 0) return;
		event.preventDefault();
		event.stopPropagation();
		cancelAnimationFrame(frame);
		svg?.setPointerCapture(event.pointerId);
		if (target.part === "anchor") selected = { c: target.c, n: target.n };
		const node = contours[target.c]![target.n]!;
		const other = target.part === "in" ? node.out : target.part === "out" ? node.in : undefined;
		drag = {
			...target,
			smooth: target.part !== "anchor" && smooth(node),
			length: other ? Math.hypot(other.x - node.x, other.y - node.y) : 0
		};
	};

	const move = (event: PointerEvent) => {
		if (!drag) return;
		const p = local(event);
		const node = contours[drag.c]![drag.n]!;
		edited = true;
		if (drag.part === "anchor") {
			const dx = p.x - node.x;
			const dy = p.y - node.y;
			for (const handle of [node.in, node.out]) {
				if (!handle) continue;
				handle.x += dx;
				handle.y += dy;
			}
			node.x = p.x;
			node.y = p.y;
			return;
		}
		node[drag.part] = p;
		if (drag.smooth) node[drag.part === "in" ? "out" : "in"] = across(node, p, drag.length);
	};

	const release = (event: PointerEvent) => {
		if (!drag) return;
		svg?.releasePointerCapture(event.pointerId);
		drag = null;
	};

	let frame = 0;

	/** Eases every point from where it was dragged back to the mark. */
	const reset = () => {
		selected = null;
		edited = false;
		const to = parsePath(DOLLY);
		if (prefersReducedMotion.current) {
			contours = to;
			return;
		}
		const from = $state.snapshot(contours) as Contour[];
		const lerp = (a: Point, b: Point, t: number) => ({
			x: a.x + (b.x - a.x) * t,
			y: a.y + (b.y - a.y) * t
		});
		const start = performance.now();
		const step = (now: number) => {
			const k = Math.min(1, (now - start) / SETTLE);
			const t = 1 - (1 - k) ** 3;
			contours = to.map((contour, c) =>
				contour.map((node, n) => {
					const was = from[c]![n]!;
					return {
						...lerp(was, node, t),
						in: node.in && was.in && lerp(was.in, node.in, t),
						out: node.out && was.out && lerp(was.out, node.out, t)
					};
				})
			);
			if (k < 1) frame = requestAnimationFrame(step);
		};
		cancelAnimationFrame(frame);
		frame = requestAnimationFrame(step);
	};

	$effect(() => () => cancelAnimationFrame(frame));
</script>

<div
	class="relative flex w-full flex-col border border-border-strong bg-background-default text-xs text-foreground-muted {className}"
>
	<div class="flex h-9 items-center justify-between border-b border-border-default pr-1 pl-sm">
		<span class="font-mono text-foreground-default">dolly.svg</span>
		<Button variant="ghost" size="mini" icon={RotateCcw} disabled={!edited} onclick={reset}>
			Reset
		</Button>
	</div>

	<div
		class="relative aspect-square min-h-0 flex-1 bg-background-canvas md:aspect-auto light:bg-background-default"
		bind:clientWidth={width}
		bind:clientHeight={height}
	>
		<svg
			bind:this={svg}
			class="absolute inset-0 block size-full select-none"
			viewBox="0 0 {width} {height}"
			role="img"
			aria-label="The Tangled mark open in a vector editor; drag its points to reshape it"
			onpointerdown={() => (selected = null)}
			onpointermove={move}
			onpointerup={release}
			onpointercancel={release}
		>
			<defs>
				<pattern
					id="hk-grid"
					x={ox}
					y={oy}
					width={unit}
					height={unit}
					patternUnits="userSpaceOnUse"
				>
					<path
						d="M{unit} 0V{unit}H0"
						fill="none"
						class="stroke-border-subtle"
						stroke-width="1"
					/>
				</pattern>
				<pattern
					id="hk-grid-major"
					x={ox}
					y={oy}
					width={unit * MAJOR}
					height={unit * MAJOR}
					patternUnits="userSpaceOnUse"
				>
					<path
						d="M0 {unit * MAJOR}V0H{unit * MAJOR}"
						fill="none"
						class="stroke-border-default"
						stroke-width="1"
					/>
				</pattern>
			</defs>
			<rect {width} {height} fill="url(#hk-grid)" />
			<rect {width} {height} fill="url(#hk-grid-major)" />
			<rect
				x={sx(0)}
				y={sy(0)}
				width={ART * unit}
				height={ART * unit}
				fill="none"
				class="stroke-border-strong"
				stroke-dasharray="2 3"
			/>

			<g transform="translate({ox} {oy}) scale({unit})">
				<path
					{d}
					fill="none"
					class="stroke-foreground-default"
					stroke-width="1.5"
					vector-effect="non-scaling-stroke"
					stroke-linejoin="round"
				/>
			</g>

			{#snippet point(target: Target, at: Point)}
				{@const on =
					same(active, target) ||
					(target.part === "anchor" &&
						selected?.c === target.c &&
						selected.n === target.n)}
				{@const fill = on ? "fill-foreground-default" : "fill-background-default"}
				<g
					role="presentation"
					class="cursor-move touch-none"
					onpointerdown={grab(target)}
					onpointerenter={() => (hovered = target)}
					onpointerleave={() => (hovered = same(hovered, target) ? null : hovered)}
				>
					<circle cx={sx(at.x)} cy={sy(at.y)} r={HIT} fill="transparent" />
					{#if target.part === "anchor"}
						<rect
							x={sx(at.x) - ANCHOR / 2}
							y={sy(at.y) - ANCHOR / 2}
							width={ANCHOR}
							height={ANCHOR}
							class={["stroke-foreground-default", fill]}
							stroke-width="1.25"
						/>
					{:else}
						<circle
							cx={sx(at.x)}
							cy={sy(at.y)}
							r={HANDLE}
							class={["stroke-foreground-default", fill]}
							stroke-width="1.25"
						/>
					{/if}
				</g>
			{/snippet}

			{#if picked}
				{#each ["in", "out"] as const as part (part)}
					{@const handle = picked[part]}
					{#if handle}
						<line
							x1={sx(picked.x)}
							y1={sy(picked.y)}
							x2={sx(handle.x)}
							y2={sy(handle.y)}
							class="pointer-events-none stroke-foreground-muted"
							stroke-width="1"
						/>
					{/if}
				{/each}
			{/if}

			{#each contours as contour, c (c)}
				{#each contour as node, n (n)}
					{@render point({ c, n, part: "anchor" }, node)}
				{/each}
			{/each}

			{#if picked}
				{#each ["in", "out"] as const as part (part)}
					{@const handle = picked[part]}
					{#if handle}
						{@render point({ ...selected!, part }, handle)}
					{/if}
				{/each}
			{/if}
		</svg>

		<div
			class="pointer-events-none absolute right-sm bottom-sm border border-border-default bg-background-default p-1.5"
			aria-hidden="true"
		>
			<svg class="size-10 text-foreground-default" viewBox="0 0 32 32">
				<path {d} fill="currentColor" />
			</svg>
		</div>
	</div>
	<Corners />
</div>
