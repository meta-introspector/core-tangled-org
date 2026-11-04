import type { SkulletTheme } from "skullet";

const colors = { base: "var(--skeleton-base)", highlight: "var(--skeleton-highlight)" };

export const skeletonTheme: SkulletTheme = {
	light: colors,
	dark: colors,
	animation: "shimmer",
	speed: "slow",
	text: { top: "ascender", bottom: "descender" }
};
