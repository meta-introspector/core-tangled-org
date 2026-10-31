import { browser } from "$app/env";

export const remToPx = (rem: number): number =>
	rem * (browser ? Number.parseFloat(getComputedStyle(document.documentElement).fontSize) : 16);
