<script lang="ts">
	import { resolve } from "$app/paths";
	import { onMount, untrack } from "svelte";
	import { prefersReducedMotion, Spring } from "svelte/motion";
	import { LOOSE, PULLED, TIGHT, type CtaState } from "#lib/components/landing/cta/cta-knot.ts";
	import { SIGNUP } from "#lib/components/landing/shell/links.ts";
	import { getThread } from "#lib/components/landing/thread/thread.svelte.ts";
	import EmailForm from "#lib/components/landing/ui/EmailForm.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";

	/*
	 * The CTA: "Come get Tangled", tied together by the thread. The rail's
	 * line runs on into it, bends into "Come" and knots off past "Tangled". Loose, the words
	 * hang apart and the thread is slack. The words are always there; when the line reaches
	 * "Come" the thread grows on through them — the hook off "Come", then the link off "get" —
	 * ties the knot past "Tangled" (the flourish, faded in), and pulling that knot tight pulls
	 * the words together. Springs, not tweens: each part keeps its momentum through the pull
	 * and the release, so the words slide in and settle with a little give.
	 */

	const thread = getThread();

	/**
	 * Spring options from a feel: `period` (ms) of one swing, `bounce` 0 (no overshoot) to 1
	 * (never settles). Svelte's spring works in 60fps frames: stiffness is ω², damping 2ζω.
	 */
	function feel(period: number, bounce: number, precision = 0.002) {
		const w = (2 * Math.PI) / ((period / 1000) * 60);
		return { stiffness: w * w, damping: 2 * (1 - bounce) * w, precision };
	}

	type Word = "come" | "get" | "tangled";
	/** In thread order: the pull reaches "Come" first and runs on down the line. */
	const WORDS: Word[] = ["come", "get", "tangled"];
	/** A beat after the line reaches "Come" before it pulls (ms). */
	const DELAY = 150;
	/** Between one word starting to move and the next (ms). */
	const STAGGER = 95;
	/** How long the hook is held under tension before it's let go (ms). */
	const HOLD = 500;
	/**
	 * Threading it, from the line reaching "Come" (ms): when each thread starts to draw on
	 * (CSS runs them off `--at`) — the hook off "Come" into "Tangled", then the link off
	 * "get". The knot is tied as the link lands, and the words pull together as the knot is
	 * pulled tight.
	 */
	const AT = { hook: 0, link: 160, knot: 460 };
	/** How long the hook and the link each take to draw on (ms). */
	const THREADS = 300;
	/** From the knot showing to it being pulled tight (ms). */
	const KNOT_PULL = 140;

	const wordSprings = {
		come: new Spring(LOOSE.come, feel(1000, 0.2)),
		get: new Spring(LOOSE.get, feel(1000, 0.2)),
		tangled: new Spring(LOOSE.tangled, feel(1100, 0.22))
	};
	const swoopSpring = new Spring(LOOSE.swoop, feel(550, 0.4));
	/** Bouncier than the words: the flourish is a loose end, so it swings past and back. */
	const tiltSpring = new Spring(LOOSE.tilt, feel(650, 0.62));

	/** Threading: the threads drawing on, then the knot. */
	let written = $state(false);
	/** Set once mounted with motion: until then the threads stand drawn. */
	let armed = $state(false);
	let timers: ReturnType<typeof setTimeout>[] = [];
	const later = (fn: () => void, ms: number) => timers.push(setTimeout(fn, ms));

	/** Threads the headline, ties the knot, and pulls it all tight as the knot closes. */
	function write() {
		written = true;
		later(pull, AT.knot + KNOT_PULL - DELAY);
	}

	function pull() {
		WORDS.forEach((w, i) =>
			later(() => (wordSprings[w].target = TIGHT[w]), DELAY + i * STAGGER)
		);
		later(() => {
			swoopSpring.target = PULLED.swoop;
		}, DELAY);
		later(() => {
			swoopSpring.target = TIGHT.swoop;
		}, DELAY + HOLD);
		// The flourish is yanked round as "Tangled" starts in, and let go a beat after the hook.
		const tug = DELAY + WORDS.indexOf("tangled") * STAGGER;
		later(() => (tiltSpring.target = PULLED.tilt), tug);
		later(() => (tiltSpring.target = TIGHT.tilt), tug + 320);
	}

	/** Straight to a state, no motion: tight for reduced motion. */
	function jump(state: CtaState) {
		timers.forEach(clearTimeout);
		timers = [];
		written = state === TIGHT;
		for (const w of WORDS) wordSprings[w].set(state[w], { instant: true });
		swoopSpring.set(state.swoop, { instant: true });
		tiltSpring.set(state.tilt, { instant: true });
	}

	const knot = $derived({
		come: wordSprings.come.current,
		get: wordSprings.get.current,
		tangled: wordSprings.tangled.current,
		swoop: swoopSpring.current
	});

	type Box = { l: number; r: number; t: number; b: number; h: number };

	let cta: HTMLElement | undefined = $state();
	let heading: HTMLElement | undefined = $state();
	let come: HTMLElement | undefined = $state();
	let get: HTMLElement | undefined = $state();
	let tangled: HTMLElement | undefined = $state();
	/** The words' laid-out boxes (tight, no offset) relative to the CTA, the em, the T's width
	 *  and the rail's x in the CTA. */
	let base = $state<{
		come: Box;
		get: Box;
		tangled: Box;
		em: number;
		tee: number;
		x0: number;
	} | null>(null);

	function measure() {
		// The word's text, inside its embossed span.
		const tee = tangled?.firstElementChild?.firstChild;
		if (!cta || !heading || !come || !get || !tangled || !tee || !thread.els.root) return;
		const cr = cta.getBoundingClientRect();
		const em = parseFloat(getComputedStyle(heading).fontSize);
		// Measured mid-animation, so take the offset it's laid out with back out: read off the
		// element that carries it (`moved`), not the springs, which can be a frame ahead of the
		// page — a jump straight to tight left the link measured from the loose words.
		// Less the room the words are padded with below for their descenders.
		const box = (el: HTMLElement, moved = el): Box => {
			const r = el.getBoundingClientRect();
			const h = r.height - parseFloat(getComputedStyle(el).paddingBottom);
			const [dx = 0, dy = 0] = getComputedStyle(moved)
				.translate.split(" ")
				.map((v) => parseFloat(v) || 0);
			const x = r.left - cr.left - dx;
			const y = r.top - cr.top - dy;
			return { l: x, r: x + r.width, t: y, b: y + h, h };
		};
		// The "T" of "Tangled": where the hook off "Come" ties in.
		const t = document.createRange();
		t.setStart(tee, 0);
		t.setEnd(tee, 1);
		const root = thread.els.root.getBoundingClientRect();
		base = {
			come: box(come),
			get: box(get),
			// "Tangled" rides with its flourish, moved by their wrapper.
			tangled: box(tangled, tangled.parentElement ?? tangled),
			em,
			tee: t.getBoundingClientRect().width,
			x0: thread.railX - (cr.left - root.left)
		};
	}

	const shift = ([dx, dy]: readonly [number, number]) => `${dx}em ${dy}em`;

	const parts = $derived.by(() => {
		if (!base) return null;
		const { em, x0 } = base;
		const at = (b: Box, [dx, dy]: readonly [number, number]): Box => ({
			l: b.l + dx * em,
			r: b.r + dx * em,
			t: b.t + dy * em,
			b: b.b + dy * em,
			h: b.h
		});
		const c = at(base.come, knot.come);
		const g = at(base.get, knot.get);
		const t = at(base.tangled, knot.tangled);
		// Pick the rail's line up where it runs and turn it into "Come": a wide bend.
		const cy = c.t + c.h * 0.55;
		const gy = g.t + g.h * 0.5;
		const lead = Math.max(x0 + 24, c.l - em * 0.28);
		const bend = Math.max(8, Math.min(em * 1.55, lead - x0));
		// The hook off "Come": out of its middle and down onto the top of the "T", near its
		// right end — tied there, so it rides with "Tangled" and only its curve springs.
		const hx = c.r + em * 0.03;
		const hy = c.t + c.h * 0.6;
		const ex = t.l + base.tee * 0.9;
		const ey = t.t + em * 0.08;
		const { reach, belly } = knot.swoop;
		return {
			// Down, round the bend (≈ a quarter circle), along to "Come".
			leadLen: cy - bend + bend * 1.55 + (lead - x0 - bend),
			paths: [
				`M${x0},0 L${x0},${cy - bend} C${x0},${cy - bend * 0.35} ${x0 + bend * 0.35},${cy} ${x0 + bend},${cy} L${lead},${cy}`,
				`M${hx},${hy} C${hx + (ex - hx) * reach},${hy + belly * em} ${ex},${hy + (ey - hy) * 0.2} ${ex},${ey}`,
				// Never backwards, if "Tangled" overshoots in towards "get".
				`M${g.r + em * 0.11},${gy} L${Math.max(g.r + em * 0.11, t.l - em * 0.11)},${gy}`
			]
		};
	});

	/**
	 * The rail's line, run on into the CTA: the lead draws as far as it has come. Under
	 * reduced motion the line stands whole, so the lead is all there.
	 */
	const spill = $derived(
		prefersReducedMotion.current && parts ? parts.leadLen + 1 : thread.spill
	);
	const arrived = $derived(!!parts && spill >= parts.leadLen - 1);
	$effect(() => {
		thread.lead = parts?.leadLen ?? 0;
	});

	// The line reaching "Come" is what writes it out and pulls the knot tight.
	$effect(() => {
		if (!arrived) return;
		thread.finished = true;
		if (!written && !prefersReducedMotion.current) write();
	});

	onMount(() => {
		measure();
		document.fonts?.ready.then(measure);
		if (prefersReducedMotion.current) jump(TIGHT);
		else armed = true;
		const ro = new ResizeObserver(measure);
		if (cta) ro.observe(cta);
		const io = new IntersectionObserver(
			() => {
				// Once pulled tight it stays tight: scrolling back up doesn't undo it.
				if (prefersReducedMotion.current) jump(TIGHT);
			},
			{ threshold: 0 }
		);
		if (heading) io.observe(heading);
		return () => {
			ro.disconnect();
			io.disconnect();
			timers.forEach(clearTimeout);
		};
	});

	$effect(() => {
		void thread.railX;
		untrack(measure);
	});
</script>

<section
	class={["cta", armed && "armed", written && "written"]}
	id="join"
	bind:this={cta}
	{@attach thread.mark("end")}
>
	<svg class="cta-thread" aria-hidden="true">
		{#if parts}
			{@const [leadD, ...rest] = parts.paths}
			<path
				d={leadD}
				stroke-dasharray="{spill} {parts.leadLen + 1}"
				visibility={spill > 0.5 ? "visible" : "hidden"}
			/>
			{@const [hook, link] = rest}
			<path
				class="drawn"
				d={hook}
				pathLength="1"
				style:--at="{AT.hook}ms"
				style:--for="{THREADS}ms"
			/>
			<path
				class="drawn"
				d={link}
				pathLength="1"
				style:--at="{AT.link}ms"
				style:--for="{THREADS}ms"
			/>
		{/if}
	</svg>

	<Container width="rail">
		<!-- As wide as the headline, so the form under it ends where "Tangled" does. -->
		<div class="fit">
			<h2 class="l-heading l-heading-display heading" bind:this={heading}>
				<span class="w" style:translate={shift(knot.come)} bind:this={come}
					><span class="dim">Come</span></span
				><span class="l2"
					><span class="w" style:translate={shift(knot.get)} bind:this={get}
						><span class="solid">get</span></span
					><span class="tw" style:translate={shift(knot.tangled)}
						><span class="w" bind:this={tangled}
							><span class="solid">Tangled</span></span
						><span
							class="flourish"
							aria-hidden="true"
							style:--at="{AT.knot}ms"
							style:rotate="{tiltSpring.current}deg"
						></span></span
					></span
				>
			</h2>
			<div class="after">
				<p class="l-body copy">
					Host an account with us, or bring your own AT Protocol account.
				</p>
				<EmailForm
					action={resolve(SIGNUP)}
					method="get"
					variant="primary"
					label="Join now"
					wide
				/>
			</div>
		</div>
	</Container>
</section>

<style>
	.cta {
		position: relative;
		padding-block: 96px 64px;
	}
	.cta-thread {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		overflow: visible;
		pointer-events: none;
		z-index: 1;
	}
	.cta-thread path {
		fill: none;
		stroke: var(--thread);
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-linejoin: round;
	}

	/* Threading it: each thread draws on in turn from `--at`, through words that are always
	   there. Only once mounted with motion; reduced motion and no script show it threaded. */
	/* "Tangled" and its flourish move together on the spring; the flourish sits outside the
	   word, past its box. The flourish: a fixed
	   41 × 91 mark 4px past the word, its knot level with the letters — 31px down the line
	   on desktop, ~10 on the smaller type. It's the exported mark as a mask, filled with the
	   thread's colour so it follows the theme, and it fades in where the knot is tied. */
	.tw {
		position: relative;
		display: inline-block;
	}
	.flourish {
		position: absolute;
		left: calc(100% + 4px);
		top: 10px;
		z-index: 1;
		width: 41.3px;
		height: 91.04px;
		background: var(--thread);
		mask: url("../assets/cta-flourish.svg") 0 0 / 100% 100% no-repeat;
		/* Turned about its knot, where it's tied off at the top. */
		transform-origin: 20% 8%;
		pointer-events: none;
	}
	.armed .flourish {
		opacity: 0;
	}
	.armed.written .flourish {
		opacity: 1;
		transition: opacity 0.4s ease var(--at);
	}
	.armed .drawn {
		stroke-dasharray: 1;
		stroke-dashoffset: 1;
		visibility: hidden;
	}
	.armed.written .drawn {
		stroke-dashoffset: 0;
		visibility: visible;
		transition:
			stroke-dashoffset var(--for) var(--ease-in-out) var(--at),
			visibility 0s var(--at);
	}

	.heading {
		position: relative;
		z-index: 2;
		margin-bottom: 24px;
		font-size: var(--text-cta);
		line-height: 1;
	}
	/* Inline-block so the knot's springs can move the words. Padded below (and the line box
	   given it back), which `measure` takes back out, so the box holds the descenders. */
	.w {
		display: inline-block;
		padding-bottom: 0.25em;
		margin-bottom: -0.25em;
	}
	.l2 {
		display: flex;
		align-items: baseline;
		gap: 1.6em;
		margin-top: -0.055em;
	}
	/* Phones: a longer line from "get" — 45px at 375 — so "Tangled"'s
	   flourish hangs clear of the copy under it. It gives way on narrower screens so the
	   flourish stays on the page. */
	@media (width < 48rem) {
		/* Pulled up into the section above's padding; the footer's own 40px top padding
		   adds to the room under the button. */
		.cta {
			--pull-gap: clamp(40px, 100vw - 330px, 72px);
			margin-top: -84px;
			padding-block: 0 96px;
		}
		/* Small phones scale it with the screen, so "Tangled" stays clear of "Come"'s end. */
		.heading {
			font-size: min(var(--text-cta), 12.4vw);
		}
		.l2 {
			gap: var(--pull-gap);
		}
		/* Where the gap gives way, the copy narrows with it, to end short of the flourish:
		   "get" (69) + gap + "Tangled" (162) + 4, less 8px of air, at the 48px type. */
		.cta .copy {
			max-width: min(300px, var(--pull-gap) + 227px);
		}
	}
	.fit {
		width: fit-content;
		max-width: 100%;
	}
	.after {
		position: relative;
		z-index: 2;
	}
	.copy {
		max-width: 240px;
		margin-bottom: 24px;
	}

	@media (width >= 64rem) {
		.flourish {
			top: 31px;
		}
		/* The page's rhythm above; the footer sits 96px under the button, which hangs 8px
		   under the section. */
		.cta {
			padding-block: var(--section-y) 104px;
		}
		.l2 {
			gap: 1.1em;
		}
	}
</style>
