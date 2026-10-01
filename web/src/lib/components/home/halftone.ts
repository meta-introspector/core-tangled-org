export const PITCH = 18;

const ROW = PITCH / 2;

const dot = (x: number, y: number, r: number) =>
	`M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;

export const halftone = (
	width: number,
	height: number,
	radius: (x: number, y: number) => number
): string => {
	const out: string[] = [];
	for (let row = 0; row * ROW <= height; row++) {
		const y = row * ROW;
		for (let x = (row % 2) * ROW; x <= width; x += PITCH) {
			const r = radius(x, y);
			if (r > 0) out.push(dot(x, y, +r.toFixed(2)));
		}
	}
	return out.join("");
};
