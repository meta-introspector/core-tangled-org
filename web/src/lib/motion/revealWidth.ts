import type { TransitionConfig } from "svelte/transition";

export const revealWidth = (
	node: Element,
	{ duration, easing }: { duration: number; easing: (t: number) => number }
): TransitionConfig => {
	const width = node.getBoundingClientRect().width;
	return {
		duration,
		easing,
		css: (t) => `overflow: clip; width: ${t * width}px; min-width: 0`
	};
};
