<script lang="ts">
	import { resolve } from "$app/paths";
	import { onMount, untrack } from "svelte";
	import { cubicInOut } from "svelte/easing";
	import { prefersReducedMotion, Spring, Tween } from "svelte/motion";
	import {
		LOOSE,
		PULLED,
		slipknot,
		TIGHT,
		type CtaState
	} from "#lib/components/landing/cta/cta-knot.ts";
	import { SIGNUP } from "#lib/components/landing/shell/links.ts";
	import { bezier, straight, trace, type Pt } from "#lib/components/landing/thread/geometry.ts";
	import Ribbon from "#lib/components/landing/thread/Ribbon.svelte";
	import { getThread } from "#lib/components/landing/thread/thread.svelte.ts";
	import EmailForm from "#lib/components/landing/ui/EmailForm.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";

	/*
	 * The CTA: "Come get Tangled", tied together by the thread. The rail's
	 * line runs on into it, bends into "Come" and knots off past "Tangled". Loose, the words
	 * hang apart and the thread is slack. The words are always there; when the line reaches
	 * "Come" the thread grows on through them — the hook off "Come", then the link off "get" —
	 * runs on out of "Tangled" into a loose slipknot, and yanking that knot tight pulls the
	 * words together. Springs, not tweens: each part keeps its momentum through the pull
	 * and the release, so the words slide in and settle with a little give.
	 *
	 * Every thread here is the rail's brush (Ribbon): the lead draws on as far as the rail's
	 * ink runs in; the hook, the link and the knot draw on over tweens, each a share of its
	 * own length, so the knot stays whole as its springs reshape it.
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
	/** Between one word starting to move and the next (ms). */
	const STAGGER = 70;
	/** How long the hook is held under tension before it's let go (ms). */
	const HOLD = 360;
	/** How long the knot is held stretched and turned, from the yank, before it's let go
	 *  (ms): the tail swings back and settles last, as the words come to rest. */
	const LET_GO = 420;
	/**
	 * Threading it, from the line reaching "Come" (ms): when each thread starts to draw on —
	 * the hook off "Come" into "Tangled", then the link off "get". As the link lands the line
	 * runs on out of "Tangled": round the slipknot's loop, then down its bight and back. The
	 * moment it's tied it's pulled: the knot cinches and the words pull together.
	 */
	const AT = { hook: 0, link: 120, knot: 270, pull: 580 };
	/** How long the hook and the link each take to draw on (ms). */
	const THREADS = 220;
	/** Drawing the slipknot (ms): round the loop, down the bight and back. */
	const KNOT = 310;

	/** How far each thread is drawn on, as a share of its length. */
	const draw = {
		hook: new Tween(0, { duration: THREADS, easing: cubicInOut }),
		link: new Tween(0, { duration: THREADS, easing: cubicInOut }),
		knot: new Tween(0, { duration: KNOT, easing: cubicInOut })
	};

	const wordSprings = {
		come: new Spring(LOOSE.come, feel(820, 0.12)),
		get: new Spring(LOOSE.get, feel(820, 0.12)),
		tangled: new Spring(LOOSE.tangled, feel(880, 0.14))
	};
	const swoopSpring = new Spring(LOOSE.swoop, feel(480, 0.3));
	/** Bouncier and slower than the words: the knot's tail is a loose end, so it swings past
	 *  and back, and it's the last thing to come to rest. */
	const tiltSpring = new Spring(LOOSE.tilt, feel(680, 0.45));
	/** The yank: quick off the mark into the stretch, then eases back into tight. */
	const cinchSpring = new Spring(LOOSE.cinch, feel(520, 0.3));

	/** Threading: the threads drawing on, then the knot. */
	let written = $state(false);
	/** Set once mounted with motion: until then the threads stand drawn. */
	let armed = $state(false);
	let timers: ReturnType<typeof setTimeout>[] = [];
	const later = (fn: () => void, ms: number) => timers.push(setTimeout(fn, ms));

	/** Threads the headline and ties the knot, then pulls it all tight. */
	function write() {
		written = true;
		later(() => (draw.hook.target = 1), AT.hook);
		later(() => (draw.link.target = 1), AT.link);
		later(() => (draw.knot.target = 1), AT.knot);
		later(pull, AT.pull);
	}

	function pull() {
		cinchSpring.target = PULLED.cinch;
		WORDS.forEach((w, i) => later(() => (wordSprings[w].target = TIGHT[w]), i * STAGGER));
		swoopSpring.target = PULLED.swoop;
		later(() => {
			swoopSpring.target = TIGHT.swoop;
		}, HOLD);
		// The knot's tail is yanked round as "Tangled" starts in, and held — stretched and
		// turned — until the words are nearly home, then let go to swing back and settle.
		const tug = WORDS.indexOf("tangled") * STAGGER;
		later(() => (tiltSpring.target = PULLED.tilt), tug);
		later(() => {
			tiltSpring.target = TIGHT.tilt;
			cinchSpring.target = TIGHT.cinch;
		}, tug + LET_GO);
	}

	/** Straight to a state, no motion: tight for reduced motion. */
	function jump(state: CtaState) {
		timers.forEach(clearTimeout);
		timers = [];
		written = state === TIGHT;
		for (const w of WORDS) wordSprings[w].set(state[w], { instant: true });
		swoopSpring.set(state.swoop, { instant: true });
		tiltSpring.set(state.tilt, { instant: true });
		cinchSpring.set(state.cinch, { instant: true });
		for (const t of Object.values(draw)) void t.set(state === TIGHT ? 1 : 0, { duration: 0 });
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
	let tie: HTMLElement | undefined = $state();
	/** The words' laid-out boxes (tight, no offset) relative to the CTA, the em, the T's width,
	 *  where the knot is tied off "Tangled" (from the word's corner) and the rail's x in the
	 *  CTA. */
	let base = $state<{
		come: Box;
		get: Box;
		tangled: Box;
		em: number;
		tee: number;
		tie: readonly [number, number];
		x0: number;
	} | null>(null);

	function measure() {
		// The word's text, inside its embossed span.
		const tee = tangled?.firstElementChild?.firstChild;
		if (!cta || !heading || !come || !get || !tangled || !tie || !tee || !thread.els.root)
			return;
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
		// The knot's anchor and the word move together, so their offset holds mid-animation.
		const tr = tangled.getBoundingClientRect();
		const kr = tie.getBoundingClientRect();
		base = {
			come: box(come),
			get: box(get),
			// "Tangled" rides with its knot, moved by their wrapper.
			tangled: box(tangled, tangled.parentElement ?? tangled),
			em,
			tee: t.getBoundingClientRect().width,
			tie: [kr.left - tr.left, kr.top - tr.top],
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
		const tied = slipknot(
			t.l + base.tie[0],
			t.t + base.tie[1],
			cinchSpring.current,
			tiltSpring.current
		);
		// Down, round the bend (≈ a quarter circle), along to "Come".
		const corner: Pt = [x0, cy - bend];
		const turned: Pt = [x0 + bend, cy];
		return {
			lead: trace([
				[x0, 0],
				corner,
				...bezier(
					[corner, [x0, cy - bend * 0.35], [x0 + bend * 0.35, cy], turned],
					Math.max(8, Math.ceil(bend))
				).slice(1),
				[lead, cy]
			]),
			hook: trace(
				bezier(
					[
						[hx, hy],
						[hx + (ex - hx) * reach, hy + belly * em],
						[ex, hy + (ey - hy) * 0.2],
						[ex, ey]
					],
					48
				)
			),
			// Never backwards, if "Tangled" overshoots in towards "get".
			link: straight([g.r + em * 0.11, gy], [Math.max(g.r + em * 0.11, t.l - em * 0.11), gy]),
			tied
		};
	});

	/**
	 * The rail's line, run on into the CTA: the lead draws as far as it has come. Under
	 * reduced motion the line stands whole, so the lead is all there.
	 */
	const spill = $derived(
		prefersReducedMotion.current && parts ? parts.lead.total + 1 : thread.spill
	);
	const arrived = $derived(!!parts && spill >= parts.lead.total - 1);
	$effect(() => {
		thread.lead = parts?.lead.total ?? 0;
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
			(entries) => {
				if (entries.some((e) => e.isIntersecting)) thread.reached = true;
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
			{@const { lead, hook, link, tied } = parts}
			<Ribbon line={lead} drawn={spill} seed={7} taper={[0, 0]} />
			<Ribbon line={hook} drawn={draw.hook.current * hook.total} seed={3} taper={[4, 6]} />
			<Ribbon
				line={link}
				drawn={draw.link.current * link.total}
				seed={4}
				width={2}
				swell={0.3}
				taper={[16, 16]}
			/>
			<Ribbon
				line={tied.line}
				drawn={draw.knot.current * tied.line.total}
				seed={6}
				swell={0.08}
				taper={[0, 6]}
				profile={tied.weight}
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
						><span class="tie" aria-hidden="true" bind:this={tie}></span></span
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

	/* Threading it: each thread draws on in turn, through words that are always there. Only
	   once mounted with motion; reduced motion and no script show it threaded. */
	/* "Tangled" and its knot move together on the spring. The knot is drawn with the
	   section's other threads, from this anchor: 4px past the word, with its knot level with
	   the letters — 31px down the line on desktop, ~10 on the smaller type — where the mark
	   it replaced sat (a fixed 41 × 91 box). */
	.tw {
		position: relative;
		display: inline-block;
	}
	.tie {
		position: absolute;
		left: calc(100% + 4px);
		top: 10px;
		width: 0;
		height: 0;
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
	   knot hangs clear of the copy under it. It gives way on narrower screens so the
	   knot stays on the page. */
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
		/* Where the gap gives way, the copy narrows with it, to end short of the knot:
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
		.tie {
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
