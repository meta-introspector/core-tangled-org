// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { Chain } from "#lib/components/landing/live.svelte.ts";

/** A workflow step: waiting, running (its mark spins) or done (ticked off). */
export type StepState = "" | "run" | "ok";

/**
 * A workflow's steps, run one after another on a Chain — so a run holds while its visual is
 * off screen and picks up where it was.
 */
export class Steps {
	states = $state<StepState[]>([]);

	constructor(private chain: Chain) {}

	/** `n` steps, all in one state. */
	reset(n: number, state: StepState = "") {
		this.states = Array.from({ length: n }, () => state);
	}

	/**
	 * Run from step `from`: a step that's running when reached ticks off, the next one spins for
	 * `ms` and so on to the end. `ticked(i)` follows each tick, `done()` the last.
	 */
	run(from: number, ms: number, done: () => void, ticked?: (i: number) => void) {
		const step = (i: number) => {
			if (this.states[i - 1] === "run") {
				this.states[i - 1] = "ok";
				ticked?.(i - 1);
			}
			if (i < this.states.length) {
				this.states[i] = "run";
				this.chain.wait(ms, () => step(i + 1));
			} else done();
		};
		step(from);
	}
}
