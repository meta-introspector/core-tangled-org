export const pickerRGB = (hex: string) =>
	hex.length === 4 ? "#" + [...hex.slice(1)].map((c) => c + c).join("") : hex.slice(0, 7);

export function fromHex(hex: string, previousHue = 0) {
	const rgb = parseInt(pickerRGB(hex).slice(1), 16);
	const r = (rgb >> 16) & 255;
	const g = (rgb >> 8) & 255;
	const b = rgb & 255;
	const max = Math.max(r, g, b);
	const delta = max - Math.min(r, g, b);
	let hue = previousHue;
	if (delta) {
		const sector =
			max === r ? (g - b) / delta : max === g ? (b - r) / delta + 2 : (r - g) / delta + 4;
		hue = (sector * 60 + 360) % 360;
	}
	return { hue, saturation: max ? delta / max : 0, value: max / 255, alpha: hex.slice(7) };
}

export function toHex({ hue, saturation, value, alpha }: ReturnType<typeof fromHex>) {
	const channel = (offset: number) => {
		const k = (offset + hue / 60) % 6;
		const intensity = value * (1 - saturation * Math.max(0, Math.min(k, 4 - k, 1)));
		return Math.round(255 * intensity)
			.toString(16)
			.padStart(2, "0");
	};
	return `#${channel(5)}${channel(3)}${channel(1)}${alpha}`;
}

const RECENT_KEY = "tangled.recentThemeColors";
const RECENT_LIMIT = 8;

const rgba = (hex: string) => (pickerRGB(hex) + (hex.slice(7) || "ff")).toLowerCase();
export const sameColor = (left: string, right: string) => rgba(left) === rgba(right);

export function rememberColor(hex: string, recent: string[]) {
	const value = (pickerRGB(hex) + hex.slice(7)).toLowerCase();
	return [value, ...recent.filter((color) => !sameColor(color, value))].slice(0, RECENT_LIMIT);
}

export function readRecentColors(): string[] {
	try {
		const raw = localStorage.getItem(RECENT_KEY);
		if (!raw || raw.length > RECENT_LIMIT * 10) return [];
		const colors = raw.split(",").filter((color) => /^#[\da-f]{6}(?:[\da-f]{2})?$/.test(color));
		return [...new Set(colors)].slice(0, RECENT_LIMIT);
	} catch {
		return [];
	}
}

export function saveRecentColors(colors: string[]) {
	try {
		localStorage.setItem(RECENT_KEY, colors.join(","));
	} catch {
		// recent colors still work for this session
	}
}
