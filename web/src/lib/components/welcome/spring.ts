// interior.dev's wizard-steps springs, sampled so CSS transitions and svelte
// transitions run the identical curve. both are overdamped (zeta > 1), which is
// why the closed form below needs no oscillating branch.
const springEasing = (stiffness: number, damping: number, mass: number, duration: number) => {
	const omega = Math.sqrt(stiffness / mass);
	const zeta = damping / (2 * Math.sqrt(stiffness * mass));
	const spread = omega * Math.sqrt(zeta * zeta - 1);
	const fast = -zeta * omega + spread;
	const slow = -zeta * omega - spread;
	const at = (seconds: number) =>
		1 - (slow * Math.exp(fast * seconds) - fast * Math.exp(slow * seconds)) / (slow - fast);
	const end = at(duration / 1000);
	return (t: number) => at((t * duration) / 1000) / end;
};

const cssLinear = (easing: (t: number) => number, steps = 20) =>
	`linear(${Array.from({ length: steps + 1 }, (_, i) => +easing(i / steps).toFixed(3)).join(", ")})`;

/** rail markers and progress connectors */
export const RAIL_DURATION = 400;
export const railEasing = springEasing(520, 40, 0.5, RAIL_DURATION);
export const RAIL_EASING = cssLinear(railEasing);

/** step panes and the card height that follows them. interior's crossfade spring
    (260/34/0.8) settles in 659ms, so it is rescaled at a constant zeta to land
    inside the 300ms budget without changing its shape. */
export const PANE_DURATION = 280;
export const paneEasing = springEasing(1438, 80, 0.8, PANE_DURATION);
export const PANE_EASING = cssLinear(paneEasing);

/** leaving is shorter and closer in, matching ui/Modal */
export const EXIT_DURATION = 140;
export const EXIT_EASING = "cubic-bezier(0.4, 0, 1, 1)";
