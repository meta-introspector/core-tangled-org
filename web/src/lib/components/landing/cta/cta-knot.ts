// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

/*
 * The knotted CTA: "Come get Tangled" tied together by the rail's thread.
 * Loose, the words hang apart and the thread is slack. When the thread arrives it pulls:
 * the words slide together on springs, "Tangled" in close to "get"; the hook off "Come" is
 * drawn taut and eases back. Off "Tangled" the line ties a slipknot, riding with the word:
 * drawn on loose — an open loop standing off the word, a short bight hanging under it —
 * then cinched: the loop collapses to a knot as its slack is pulled down into the bight,
 * which drops long. Yanked round its knot as it's cinched, it swings back to hang.
 *
 * Word offsets and the hook are in em of the headline, so the pull scales with the type.
 * The knot is in px, like the rail's: the line's brush is the same at every type size.
 * Tight is the laid-out position (no offset).
 */

import { bezier, trace, type Line, type Pt } from "#lib/components/landing/thread/geometry.ts";

type Offset = readonly [dx: number, dy: number];

/** The hook off "Come" onto the top of the "T": how far along it runs before it turns down
 *  (a share of the way across, 0–1), its belly.
 *  Its ends are tied to the words, so only its shape moves on its own. */
export interface Swoop {
	reach: number;
	belly: number;
}

export interface CtaState {
	come: Offset;
	get: Offset;
	tangled: Offset;
	swoop: Swoop;
	/** The slipknot off "Tangled", turned about its knot (deg, clockwise). */
	tilt: number;
	/** How far the slipknot is pulled: 0 loose, 1 tight (a spring can carry it past). */
	cinch: number;
}

export const LOOSE: CtaState = {
	come: [0.3, 0],
	get: [-0.42, 0.08],
	tangled: [1.5, 0.08],
	swoop: { reach: 0.9, belly: 0.22 },
	tilt: 8,
	cinch: 0
};

/** Under tension, mid-pull: where the hook is drawn, and the slipknot yanked — stretched
 *  past tight and turned round — before they're let go. */
export const PULLED: Pick<CtaState, "swoop" | "tilt" | "cinch"> = {
	swoop: { reach: 0.6, belly: -0.06 },
	tilt: -14,
	cinch: 1.22
};

export const TIGHT: CtaState = {
	come: [0, 0],
	get: [0, 0],
	tangled: [0, 0],
	swoop: { reach: 0.75, belly: 0 },
	tilt: 0,
	cinch: 1
};

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

export interface Slipknot {
	/** One line: out of the word, round the loop, back across itself, down the bight and
	 *  back up into the knot. */
	line: Line;
	/** The brush along it: even round the loop, heavy down the near strand, light back up
	 *  the far one, as in the mark. */
	weight: (s: number, total: number) => number;
	/** The knot's centre: what the tilt turns about. */
	knot: Pt;
}

/** Points round a circle, from `from` to `to` (radians, screen angles: y down). */
function arc(cx: number, cy: number, r: number, from: number, to: number): Pt[] {
	const n = Math.max(8, Math.ceil((Math.abs(to - from) * r) / 1.5));
	const out: Pt[] = [];
	for (let i = 0; i <= n; i++) {
		const a = from + ((to - from) * i) / n;
		out.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
	}
	return out;
}

/**
 * The slipknot off "Tangled", as lines for the ribbon: the line comes out of the word,
 * loops up and round anticlockwise, cuts back down across itself and hangs in a bight —
 * a teardrop, the near strand dropping nearly straight, the far one running out and back
 * up into the knot. `ax`/`ay` is the knot's anchor — 4px past the word, level with its
 * letters — and tight, it sits where the exported mark did (a 41 × 91 box, its knot ~5
 * in from the corner).
 *
 * Cinching takes the slack out of the loop and lets it down into the bight: the loop's
 * radius falls from 11 to 4 while the bight drops ~30px on each strand. Past 1 the loop
 * bites smaller still and the bight overshoots, then springs back. The tail — everything
 * after the loop — is turned by `tilt` about the knot.
 */
export function slipknot(ax: number, ay: number, cinch: number, tilt: number): Slipknot {
	const c = cinch;
	const r = Math.max(2.6, lerp(11, 4, c));
	// Where the line leaves the word: the letters' mid-height. The loop stands up off it,
	// and drifts right as it grows so its near side clears the word.
	const sy = ay + 9.5;
	const kx = ax + 5.5 + (r - 4);
	const ky = sy - r;
	// The bight: its round bottom drops as it's pulled, and narrows a little.
	const ru = lerp(13, 10, c);
	const uy = lerp(ay + 48, ay + 81, c);
	const lx = ax + 22 - ru;
	const rx = ax + 22 + ru;

	const a = (tilt * Math.PI) / 180;
	const cos = Math.cos(a);
	const sin = Math.sin(a);
	const turn = ([x, y]: Pt): Pt => {
		const dx = x - kx;
		const dy = y - ky;
		return [kx + dx * cos - dy * sin, ky + dx * sin + dy * cos];
	};

	// Out of the loop at 135° (its lower left), heading down and right at 45°: straight
	// across the line it came in on, then on down the near strand.
	const h = Math.SQRT1_2;
	const exit: Pt = [kx - h * r, ky + h * r];
	const across = 0.414 * r + 4;
	const out: Pt = [exit[0] + h * across, exit[1] + h * across];
	const reach = 8 + r * 0.6;
	const drop = uy - out[1];

	const loop: Pt[] = [
		[ax - 6, sy],
		[kx, sy],
		// Anticlockwise from the bottom (90°) round to 135°: 315° of it.
		...arc(kx, ky, r, Math.PI / 2, Math.PI / 2 - (Math.PI * 7) / 4).slice(1)
	];
	const near = bezier(
		[out, [out[0] + h * reach, out[1] + h * reach], [lx + 2.5, uy - 0.55 * drop], [lx, uy]],
		32
	);
	const join = 9;
	const [jx, jy] = near[join];
	const [nx, ny] = near[join + 1];
	const along = Math.hypot(nx - jx, ny - jy);
	const lead = 0.3 * (uy - jy);
	const toward: Pt = [((nx - jx) / along) * lead, ((ny - jy) / along) * lead];
	const bight: Pt[] = [exit, ...near, ...arc(ax + 22, uy, ru, Math.PI, 0).slice(1)];
	const tail: Pt[] = [
		...bight,
		...bezier(
			[
				[rx, uy],
				[rx + 4, uy - 0.45 * (uy - jy)],
				[jx + toward[0], jy + toward[1]],
				[jx, jy]
			],
			32
		).slice(1),
		...near.slice(2, join).reverse()
	];
	// Sampled finer than the rail: the loop is small, and the brush's edge is drawn
	// sample to sample.
	const line = trace([...loop, ...tail.slice(1).map(turn)], 1);
	// Even to the loop's end, then heavy to the bottom of the bight and light back up: by
	// where along the line the loop ends and the bight bottoms out.
	const loopEnd = trace(loop, 1).total / line.total;
	const bottom = loopEnd + ((1 - loopEnd) * bight.length) / tail.length;
	const ease = (t: number) => t * t * (3 - 2 * t);
	const weight = (s: number, total: number) => {
		const f = s / total;
		if (f < loopEnd) return 1;
		const up = ease(Math.max(0, Math.min(1, (f - loopEnd) / 0.06)));
		const down = ease(Math.max(0, Math.min(1, (f - (bottom - 0.08)) / 0.16)));
		return lerp(lerp(1, 1.25, up), 0.72, down);
	};
	return { line, weight, knot: [kx, ky] };
}
