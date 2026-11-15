<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { resolve } from "$app/paths";
	import { onMount } from "svelte";
	import { cubicInOut } from "svelte/easing";
	import { prefersReducedMotion, Tween } from "svelte/motion";
	import { MediaQuery } from "svelte/reactivity";
	import IsoStack from "#lib/components/landing/hero/IsoStack.svelte";
	import { mockActivity } from "#lib/components/landing/hero/mock.ts";
	import type { Notification } from "#lib/components/landing/hero/notifications.ts";
	import Knot from "#lib/components/landing/thread/Knot.svelte";
	import Ribbon from "#lib/components/landing/thread/Ribbon.svelte";
	import { sample, type Pt } from "#lib/components/landing/thread/geometry.ts";
	import { getThread } from "#lib/components/landing/thread/thread.svelte.ts";
	import EmailForm from "#lib/components/landing/ui/EmailForm.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";
	import Heading from "#lib/components/landing/ui/Heading.svelte";

	/*
	 * The hero: the headline beside the notification stack, tied onto the thread above and
	 * below. The stage is the 440 × 356 stack frame, scaled to its column; everything on it is
	 * placed in the frame's units.
	 *
	 * On load: the top thread draws down to its knot, the knot ties, the stack lands, the
	 * bottom knot ties and the rail takes over (Thread.intro).
	 */

	/** The live activity, fetched after the page loads; until then, or when no timeline could
	 *  be reached, the stack shows a recorded snapshot instead. */
	let { activity }: { activity?: Notification[] | null } = $props();

	const thread = getThread();
	const notifications = $derived(activity ?? mockActivity);
	const replay = $derived(!activity);

	/** The stage's frame. */
	const FRAME_W = 440;
	/** The knots over and under the stack, by their centres. */
	const TOP_KNOT: Pt = [159.9, 48.1];
	const BOTTOM_KNOT: Pt = [167.9, 330.1];
	/** The bottom thread's curl, where it leaves the knot. */
	const CURL = { x: 129, y: 322, w: 84.9, h: 251.5 };
	/** The top thread (215.5 × 226 at (0, -177)), traced down its
	 *  centre: in from the top left, a loop, and down to the knot. Narrow screens draw it
	 *  mirrored about the knot, in from the right. */
	const TOP_THREAD: Pt[] = [
		[12, 31],
		[30, 53],
		[50, 71],
		[75, 88],
		[105, 103],
		[135, 112],
		[162, 115],
		[185, 111],
		[205, 99],
		[213.5, 85],
		[211, 74],
		[203, 72],
		[191, 77],
		[180, 88],
		[172, 104],
		[167, 120],
		[163.5, 145],
		[161, 172],
		[160, 200],
		[159.9, 225]
	].map(([x, y]): Pt => [x, y - 177]);
	/** How far the top thread fades in from nothing: its first stretch, or on stacked screens,
	 *  where it runs up behind the join CTA, all the way to its loop. */
	const FADE_IN = 40;
	const FADE_TO_LOOP = 260;
	const stacked = new MediaQuery("width < 48rem", false);

	let stage: HTMLElement | undefined = $state();
	let scale = $state(1);
	let mirrored = $state(false);

	const top = $derived(
		sample(
			mirrored ? TOP_THREAD.map(([x, y]): Pt => [2 * TOP_KNOT[0] - x, y]) : TOP_THREAD,
			1.5
		)
	);
	const rise = $derived(
		-Math.min(...top.pts.filter((_, i) => top.len[i] >= FADE_TO_LOOP).map(([, y]) => y)) /
			FRAME_W
	);
	const topDrawn = new Tween(0, { duration: 420, easing: cubicInOut });

	const topTied = $derived(thread.intro !== "waiting" && thread.intro !== "top");
	const bottomTied = $derived(thread.intro === "bottom" || thread.intro === "done");

	function fit() {
		if (!stage) return;
		scale = stage.clientWidth / FRAME_W;
		mirrored = !thread.desktop.current;
	}

	onMount(() => {
		fit();
		const ro = new ResizeObserver(fit);
		if (stage) ro.observe(stage);

		// The load sequence, straight away: nothing in it measures type, and the rail
		// re-measures itself once the fonts are in.
		let cancelled = false;
		if (prefersReducedMotion.current) {
			topDrawn.set(top.total, { duration: 0 });
			thread.intro = "stack";
		} else {
			thread.intro = "top";
			void topDrawn.set(top.total).then(() => {
				if (cancelled) return;
				// The knot ties, then the stack lands off it.
				thread.intro = "stack";
			});
		}
		return () => {
			cancelled = true;
			ro.disconnect();
		};
	});

	$effect(() => {
		void thread.desktop.current;
		fit();
	});
</script>

<div class="hero">
	<Container width="hero" class="hero-grid">
		<div class="copy">
			<Heading
				level={1}
				size="display"
				solid="Your code forge"
				dim="for the next decade"
				stacked
			/>
			<p class="body">
				Open source, federated and built for the future of code collaboration.
			</p>
			<EmailForm
				action={resolve("/signup")}
				method="get"
				variant="primary"
				label="Join now"
				wide
			/>
		</div>

		<div class="hero-stage" style:--rise={rise} bind:this={stage}>
			<div class="frame" style:--s={scale}>
				<svg class="top-thread" aria-hidden="true">
					<Ribbon
						line={top}
						drawn={topDrawn.current}
						width={1.8 / scale}
						seed={3}
						fadeIn={stacked.current ? FADE_TO_LOOP : FADE_IN}
					/>
				</svg>
				<div class="knots" style:--knot-scale={1 / scale}>
					<Knot x={TOP_KNOT[0]} y={TOP_KNOT[1]} tied={topTied} />
					<Knot x={BOTTOM_KNOT[0]} y={BOTTOM_KNOT[1]} tied={bottomTied} />
				</div>

				<IsoStack
					{notifications}
					{replay}
					shown={topTied}
					onlanded={() => (thread.intro = "bottom")}
				/>

				<!-- Where the rail's line starts, and the curl it takes on desktop. -->
				<span
					class="mark start"
					style:--x="{BOTTOM_KNOT[0]}px"
					style:--y="{BOTTOM_KNOT[1]}px"
					{@attach thread.mark("start")}
				></span>
				<span
					class="mark curl"
					style:--x="{CURL.x}px"
					style:--y="{CURL.y}px"
					style:width="{CURL.w}px"
					style:height="{CURL.h}px"
					{@attach thread.mark("curl")}
				></span>
			</div>
		</div>
	</Container>
</div>

<style>
	.hero {
		position: relative;
		z-index: 3;
	}

	.hero :global(.hero-grid) {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		padding-block: 48px 0;
	}

	.copy {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		container-type: inline-size;
	}
	/* Each half on one line, sized down to the column when it wouldn't fit. */
	.copy :global(h1) {
		margin-bottom: 24px;
		font-size: min(var(--text-display), 12cqi);
		white-space: nowrap;
	}
	/* On load the copy rises in, a line after the line before it. */
	.copy > :global(*) {
		animation: copy-in 600ms cubic-bezier(0.22, 1, 0.36, 1) both;
		animation-delay: calc(80ms + var(--i, 0) * 90ms);
	}
	.copy > :global(:nth-child(2)) {
		--i: 1;
	}
	.copy > :global(:nth-child(3)) {
		--i: 2;
	}
	.copy > :global(:nth-child(4)) {
		--i: 3;
	}
	/* Not quite 0: chrome skips fully transparent text as a largest-contentful-paint
	   candidate, so the headline would never count and a late avatar in the stack would. */
	@keyframes copy-in {
		from {
			opacity: 0.01;
			translate: 0 14px;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.copy > :global(*) {
			animation: none;
		}
	}
	/* The lead and body at the feature beats' title and copy sizes (features.css). */
	.lead {
		margin: 0 0 24px;
		font-size: 1.125rem;
		font-weight: 590;
		line-height: 1.4;
		letter-spacing: -0.01em;
		color: var(--text);
	}
	.body {
		max-width: 421px;
		margin: 0 0 40px;
		font-size: 1rem;
		font-weight: 450;
		line-height: 1.5;
		letter-spacing: -0.01em;
		color: var(--muted);
	}

	/* The stack frame, scaled to the column (--s). It overhangs its box: the threads run
	   above and below it, and the cards lie across it. */
	.hero-stage {
		position: relative;
		width: min(100%, 440px);
		aspect-ratio: 440 / 356;
		margin: calc(min(100%, 440px) * var(--rise) + 40px) auto 0;
	}
	.frame {
		position: absolute;
		left: 0;
		top: 0;
		width: 440px;
		height: 356px;
		scale: var(--s);
		transform-origin: 0 0;
	}
	.top-thread {
		position: absolute;
		left: 0;
		top: 0;
		width: 1px;
		height: 1px;
		overflow: visible;
	}
	/* Over the stack, so the threads tie on top of the cards — but click-through, so the
	   cards' links stay reachable. */
	.knots {
		position: absolute;
		inset: 0;
		z-index: 20;
		pointer-events: none;
	}
	.knots :global(.knot) {
		scale: var(--knot-scale);
	}

	.mark {
		position: absolute;
		left: 0;
		top: 0;
		translate: var(--x) var(--y);
		pointer-events: none;
	}
	.mark.start {
		width: 1px;
		height: 1px;
		translate: calc(var(--x) - 0.5px) calc(var(--y) - 0.5px);
	}
	/* Stacked on narrow screens: the frame shifted so the stack, which sits left of the
	   frame's middle (its cards centre on x 162 of 440), is centred in the column. */
	@media (width < 48rem) {
		.frame {
			translate: calc(58px * var(--s)) 0;
		}
	}
	/* The curl is the desktop's; below that the line hooks off the knot (ThreadRail). */
	.mark.curl {
		display: none;
	}

	@media (width >= 48rem) {
		.lead {
			font-size: 1.25rem;
		}
		.hero :global(.hero-grid) {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			align-items: center;
			column-gap: var(--hero-gap);
			min-height: 560px;
			padding-block: 140px 120px;
		}
		.copy {
			grid-column: 2;
			grid-row: 1;
		}
		.hero-stage {
			grid-column: 1;
			grid-row: 1;
			margin: 0;
		}
	}

	@media (width >= 64rem) {
		.hero :global(.hero-grid) {
			min-height: calc(100svh - var(--nav-h));
			padding-block: 120px 160px;
		}
		.mark.curl {
			display: block;
		}
	}
</style>
