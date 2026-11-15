<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import type { HTMLButtonAttributes } from "svelte/elements";

	/**
	 * A knot tied in the thread: two strands of the line, bent where it's
	 * tied, and two loops wrapped round it. Each part is the exported vector, drawn as a CSS mask
	 * in the thread's colour, so it follows the theme. Tying is wired up part by part — the
	 * line bends in, a loop wraps from each side, the last strand pulls through, and the whole
	 * knot is pulled tight with a little overshoot. Untying fades it away.
	 *
	 * Placed by its centre on the line: `x` / `y` in its positioned parent. With `label` it's
	 * a button (the desktop rail's knots jump to their section); without, decoration.
	 *
	 * Where the line ends at the knot (the hero's), its last strand is the line's end. With
	 * `through`, the line runs straight on through it (the rail's): the knot only hides the
	 * line where its strands bend off it.
	 */
	interface Props extends Omit<HTMLButtonAttributes, "children"> {
		x: number;
		y: number;
		tied: boolean;
		label?: string;
		/** Turned off the vertical, in degrees (the CTA's knot hangs off the headline). */
		angle?: number;
		/** Its section is the one on screen. */
		current?: boolean;
		through?: boolean;
	}

	let {
		x,
		y,
		tied,
		label,
		angle = 0,
		current = false,
		through = false,
		class: className,
		...rest
	}: Props = $props();
</script>

{#if label}
	<button
		type="button"
		{...rest}
		class={["knot", tied && "tied", through && "through", className]}
		style:--x="{x}px"
		style:--y="{y}px"
		style:--angle="{angle}deg"
		aria-label={label}
		aria-current={current ? "location" : undefined}
		tabindex={tied ? 0 : -1}
		disabled={!tied}
	>
		{@render glyph()}
		<span class="tip" aria-hidden="true">{label}</span>
	</button>
{:else}
	<span
		class={["knot", tied && "tied", through && "through", className]}
		style:--x="{x}px"
		style:--y="{y}px"
		style:--angle="{angle}deg"
		aria-hidden="true"
	>
		{@render glyph()}
	</span>
{/if}

{#snippet glyph()}
	<span class="glyph">
		<i class="gap"></i>
		<i class="strand top"></i>
		<i class="strand bottom"></i>
		<i class="loop left"></i>
		<i class="loop left edge"></i>
		<i class="loop right"></i>
		<i class="loop right edge"></i>
	</span>
{/snippet}

<style>
	/* The glyph is a 7.28 × 19.94 box, the line running through it at x 5.3, drawn a
	   little larger: its strands are 1.5 wide, so at that size they're as thick as the
	   line's brush (1.8px) they run on from. */
	.knot {
		--size: 1.2;
		--w: calc(7.28px * var(--size));
		--h: calc(19.94px * var(--size));
		--line: calc(5.3px * var(--size));
		position: absolute;
		left: 0;
		top: 0;
		display: block;
		width: var(--w);
		height: var(--h);
		padding: 0;
		border: 0;
		background: none;
		translate: calc(var(--x) - var(--line)) calc(var(--y) - var(--h) / 2);
		rotate: var(--angle);
		transform-origin: var(--line) 50%;
		pointer-events: none;
	}
	button.knot.tied {
		pointer-events: auto;
		cursor: pointer;
	}
	/* A bigger target than the glyph. */
	button.knot::before {
		content: "";
		position: absolute;
		inset: -6px -12px;
	}
	button.knot:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 4px;
		border-radius: 3px;
	}

	.glyph {
		position: absolute;
		inset: 0;
	}
	.knot.tied .glyph {
		animation: pull 0.26s var(--ease-pop-strong) 0.14s both;
	}
	.glyph > i {
		position: absolute;
		inset: 0;
		background: var(--thread);
		mask: var(--part) center / 100% 100% no-repeat;
		opacity: 0;
		transition: opacity 0.12s ease;
	}
	/* Hides the line behind the knot; the strands draw it back in, bent. */
	.gap {
		--part: linear-gradient(#000 0 0);
		inset: 24.8% 0.2% 5.5% 39.6% !important;
		background: var(--bg) !important;
	}
	.strand.top {
		--part: url("../assets/knot/strand-top.svg");
	}
	.strand.bottom {
		--part: url("../assets/knot/strand-bottom.svg");
	}
	/* The line runs straight on through: the knot hides it only where its strands bend off
	   it, from 3 to 17.5 of 19.94 — either side they run on its centre — and both strands
	   are drawn whole, so it eases into the knot and out again as in the drawing. */
	.knot.through .gap {
		inset: 15% 0.2% 12.2% 39.6% !important;
	}
	.loop.left {
		--part: url("../assets/knot/loop-left.svg");
		transform-origin: 62% 42%;
	}
	.loop.right {
		--part: url("../assets/knot/loop-right.svg");
		transform-origin: 55% 52%;
	}
	.loop.edge {
		background: var(--bg);
	}
	.loop.left.edge {
		--part: url("../assets/knot/loop-left-edge.svg");
	}
	.loop.right.edge {
		--part: url("../assets/knot/loop-right-edge.svg");
	}

	/* Tying, part by part: the line bends in, a loop wraps from each side, the last strand
	   pulls through. */
	.knot.tied .glyph > i {
		opacity: 1;
		transition: none;
	}
	.knot.tied .gap,
	.knot.tied .strand.top {
		animation: bend 0.08s var(--ease-out) both;
	}
	.knot.tied .loop.left {
		animation: wrap-left 0.16s var(--ease-pop) 0.04s both;
	}
	.knot.tied .loop.right {
		animation: wrap-right 0.16s var(--ease-pop) 0.09s both;
	}
	.knot.tied .strand.bottom {
		animation: through 0.1s var(--ease-out) 0.14s both;
	}

	@keyframes bend {
		from {
			clip-path: inset(0 0 100% 0);
		}
		to {
			clip-path: inset(0 0 0 0);
		}
	}
	@keyframes through {
		from {
			clip-path: inset(0 0 100% 0);
		}
		to {
			clip-path: inset(0 0 0 0);
		}
	}
	@keyframes wrap-left {
		from {
			opacity: 0;
			scale: 0 0.6;
		}
	}
	@keyframes wrap-right {
		from {
			opacity: 0;
			scale: 0 0.6;
		}
	}
	@keyframes pull {
		from {
			scale: 1.18 1.08;
		}
	}

	/* The label, beside the rail's knots on hover or focus (desktop). */
	.tip {
		position: absolute;
		left: calc(var(--w) + 14px);
		top: 50%;
		padding: 4px 8px;
		border-radius: 6px;
		background: var(--text);
		color: var(--bg);
		font-family: var(--font-body);
		font-size: 0.75rem;
		font-weight: 500;
		line-height: 1.4;
		letter-spacing: -0.01em;
		white-space: nowrap;
		translate: 0 -50%;
		rotate: calc(-1 * var(--angle));
		opacity: 0;
		pointer-events: none;
		transition:
			opacity 0.15s ease,
			translate 0.2s var(--ease-out);
	}
	button.knot:hover .tip,
	button.knot:focus-visible .tip {
		opacity: 1;
		translate: 4px -50%;
	}

	@media (prefers-reduced-motion: reduce) {
		.knot.tied .glyph,
		.knot.tied .glyph > i {
			animation: none;
		}
	}
</style>
