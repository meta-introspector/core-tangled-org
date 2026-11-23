import { on } from "svelte/events";

export class PageDock {
	top = $state(0);
	flush = $state(false);
	#stickyTop: () => number;

	constructor(stickyTop: () => number = () => 0) {
		this.#stickyTop = stickyTop;
	}

	attach = (shell: HTMLElement) => {
		const measure = () => {
			const stickyTop = this.#stickyTop();
			this.top = window.scrollY + shell.getBoundingClientRect().top - stickyTop;
			const card = shell.firstElementChild?.getBoundingClientRect();
			this.flush =
				card !== undefined &&
				card.top <= stickyTop + 0.5 &&
				card.bottom >= window.innerHeight - 0.5;
		};
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(shell);
		const offScroll = on(window, "scroll", measure, { passive: true });
		const offResize = on(window, "resize", measure);
		return () => {
			observer.disconnect();
			offScroll();
			offResize();
		};
	};
}

export const followPage = (scroller: HTMLElement, dockTop: number): number => {
	const max = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
	const position = Math.min(Math.max(0, window.scrollY - dockTop), max);
	if (Math.abs(scroller.scrollTop - position) >= 0.5) scroller.scrollTop = position;
	return max;
};
