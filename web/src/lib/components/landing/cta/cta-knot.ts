/*
 * The knotted CTA: "Come get Tangled" tied together by the rail's thread.
 * Loose, the words hang apart and the thread is slack. When the thread arrives it pulls:
 * the words slide together on springs, "Tangled" in close to "get"; the hook off "Come" is
 * drawn taut and eases back. The flourish off "Tangled" is the exported mark, riding with it:
 * yanked round its knot as it's cinched, then swinging back to hang.
 *
 * Word offsets and the hook are in em of the headline, so the pull scales with the type.
 * Tight is the laid-out position (no offset).
 */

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
	/** The flourish off "Tangled", turned about its knot (deg, clockwise). */
	tilt: number;
}

export const LOOSE: CtaState = {
	come: [0.3, 0],
	get: [-0.42, 0.08],
	tangled: [1.5, 0.08],
	swoop: { reach: 0.9, belly: 0.22 },
	tilt: 8
};

/** Under tension, mid-pull: where the hook is drawn, and the flourish yanked round, before
 *  they're let go. */
export const PULLED: Pick<CtaState, "swoop" | "tilt"> = {
	swoop: { reach: 0.6, belly: -0.06 },
	tilt: -14
};

export const TIGHT: CtaState = {
	come: [0, 0],
	get: [0, 0],
	tangled: [0, 0],
	swoop: { reach: 0.75, belly: 0 },
	tilt: 0
};
