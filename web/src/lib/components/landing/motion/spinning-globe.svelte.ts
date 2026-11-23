// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import { prefersReducedMotion } from "svelte/motion";

/**
 * The behaviour of a turning, draggable earth — no styling. A component creates one, attaches
 * it to the element that should take the drag, draws the earth at `rotation` and renders
 * `place(...)` however its KV looks.
 *
 * Orthographic, rotated as d3-geo's `rotate([λ, φ])`: `centre` faces the viewer at rest.
 * Idles eastward; dragging spins (horizontal) and tilts (vertical); release keeps the throw's
 * momentum, then eases back to idle speed and the resting tilt. The spin only runs between
 * `spin()` and its teardown, so the component ties it to its `Live`; reduced motion drops
 * the idle spin (dragging still works).
 */

export interface Place {
	lon: number;
	lat: number;
}

export interface GlobeOptions {
	/** Rendered diameter in px. */
	size: number;
	/** [lon, lat] facing the viewer at rest. */
	centre: [number, number];
}

const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);
const RAD = Math.PI / 180;
/** Idle spin, °/s eastward. */
const IDLE = 8;
/** Degrees of rotation per px dragged. */
const DRAG = 0.5;
/** How far the tilt may be dragged from rest, in °. */
const TILT_RANGE = 50;

export class SpinningGlobe {
	rotation = $state.raw<[number, number]>([0, 0]);
	dragging = $state(false);

	readonly size: number;
	readonly #restTilt: number;
	/** Spin speed, °/s eastward; shared by the spin loop and the drag's throw. */
	#velocity = IDLE;
	/** Restarts a spin loop that settled and stopped (reduced motion), for a new drag. */
	#wake: (() => void) | undefined;

	constructor({ size, centre }: GlobeOptions) {
		this.size = size;
		this.rotation = [-centre[0], -centre[1]];
		this.#restTilt = -centre[1];
	}

	/**
	 * Where each place sits on screen and how present it is, from its angle to the centre of
	 * view: `front` rises as it comes over the horizon (90° → 78°), `facing` as it turns
	 * towards the viewer (62° → 48°). Both follow the rotation continuously.
	 */
	place<T extends Place>(places: T[]) {
		const [lambda, phi] = this.rotation;
		const [cosPhi, sinPhi] = [Math.cos(phi * RAD), Math.sin(phi * RAD)];
		const r = this.size / 2;
		return places.map((p) => {
			const lon = (p.lon + lambda) * RAD;
			const lat = p.lat * RAD;
			const x = Math.cos(lat) * Math.cos(lon);
			const z = Math.sin(lat);
			const depth = Math.min(Math.max(x * cosPhi - z * sinPhi, -1), 1);
			const angle = Math.acos(depth) / RAD;
			return {
				...p,
				x: r + (r - 1) * Math.cos(lat) * Math.sin(lon),
				y: r - (r - 1) * (z * cosPhi + x * sinPhi),
				front: clamp01((90 - angle) / 12),
				facing: clamp01((62 - angle) / 14)
			};
		});
	}

	/**
	 * Turn the globe until the returned teardown is called. A globe that has come to rest
	 * (reduced motion) stops the loop until it's dragged again.
	 */
	spin() {
		let frame = 0;
		let last = 0;
		// Reduced motion starts still rather than easing down from the idle spin.
		if (prefersReducedMotion.current) this.#velocity = 0;

		const tick = (now: number) => {
			const dt = last ? Math.min((now - last) / 1000, 0.05) : 0;
			last = now;
			if (!this.dragging) {
				// Ease the spin back to idle and the tilt back to rest — no snap after a drag.
				const idle = prefersReducedMotion.current ? 0 : IDLE;
				this.#velocity += (idle - this.#velocity) * (1 - Math.exp(-dt * 1.2));
				const [lambda, phi] = this.rotation;
				if (
					idle === 0 &&
					Math.abs(this.#velocity) < 0.01 &&
					Math.abs(this.#restTilt - phi) < 0.01
				) {
					// At rest: nothing to draw until the next drag wakes the loop.
					this.#velocity = 0;
					frame = 0;
					last = 0;
					return;
				}
				this.rotation = [
					lambda + this.#velocity * dt,
					phi + (this.#restTilt - phi) * (1 - Math.exp(-dt * 2.5))
				];
			}
			frame = requestAnimationFrame(tick);
		};

		this.#wake = () => {
			if (!frame) frame = requestAnimationFrame(tick);
		};
		frame = requestAnimationFrame(tick);
		return () => {
			cancelAnimationFrame(frame);
			this.#wake = undefined;
		};
	}

	/** Listen for drags on `el`. Returns the teardown. */
	attach(el: HTMLElement) {
		let x = 0;
		let y = 0;
		let t = 0;

		const down = (e: PointerEvent) => {
			// Keep receiving moves outside the element; a failed capture shouldn't stop the drag.
			try {
				el.setPointerCapture(e.pointerId);
			} catch {
				/* pointer already gone */
			}
			this.dragging = true;
			[x, y, t] = [e.clientX, e.clientY, performance.now()];
			this.#velocity = 0;
			this.#wake?.();
		};

		const move = (e: PointerEvent) => {
			if (!this.dragging) return;
			const now = performance.now();
			const dLambda = (e.clientX - x) * DRAG;
			const [lambda, phi] = this.rotation;
			const tilt = phi - (e.clientY - y) * DRAG;
			this.rotation = [
				lambda + dLambda,
				Math.min(Math.max(tilt, this.#restTilt - TILT_RANGE), this.#restTilt + TILT_RANGE)
			];
			// Smoothed throw speed, in °/s.
			this.#velocity =
				0.7 * this.#velocity + 0.3 * (dLambda / Math.max((now - t) / 1000, 0.001));
			[x, y, t] = [e.clientX, e.clientY, now];
		};

		const up = () => {
			this.dragging = false;
			// A pause before letting go means no throw.
			if (performance.now() - t > 80) this.#velocity = 0;
		};

		el.addEventListener("pointerdown", down);
		el.addEventListener("pointermove", move);
		el.addEventListener("pointerup", up);
		el.addEventListener("pointercancel", up);

		return () => {
			el.removeEventListener("pointerdown", down);
			el.removeEventListener("pointermove", move);
			el.removeEventListener("pointerup", up);
			el.removeEventListener("pointercancel", up);
		};
	}
}
