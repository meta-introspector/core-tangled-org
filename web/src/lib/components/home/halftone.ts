export const PITCH = 18;

const ROW = PITCH / 2;

export interface Normal {
	x: number;
	y: number;
	z: number;
}

const round = (n: number) => +n.toFixed(2);

const dot = (x: number, y: number, r: number, squash = 1, angle = 0) => {
	const rx = round(r * squash);
	const ry = round(r);
	const dx = round(Math.cos(angle) * rx);
	const dy = round(Math.sin(angle) * rx);
	const tilt = round((angle * 180) / Math.PI);
	return `M${round(x) - dx} ${round(y) - dy}a${rx} ${ry} ${tilt} 1 0 ${2 * dx} ${2 * dy}a${rx} ${ry} ${tilt} 1 0 ${-2 * dx} ${-2 * dy}z`;
};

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
			if (r > 0) out.push(dot(x, y, r));
		}
	}
	return out.join("");
};

export const sphere = (
	width: number,
	height: number,
	center: { x: number; y: number },
	radius: number,
	size: (normal: Normal) => number,
	pitch = PITCH
): string => {
	const step = pitch / radius;
	const span = Math.floor(Math.PI / 2 / step);
	const out: string[] = [];
	for (let row = -2 * span; row <= 2 * span; row++) {
		const turn = (row * step) / 2;
		const shift = Math.abs(row % 2) / 2;
		for (let col = -span; col <= span; col++) {
			const tilt = (col + shift) * step;
			const ring = Math.cos(tilt);
			const nx = Math.sin(tilt);
			const ny = ring * Math.sin(turn);
			const nz = ring * Math.cos(turn);
			const x = center.x + radius * nx;
			const y = center.y + radius * ny;
			if (nz <= 0 || x < -pitch || x > width + pitch || y < -pitch || y > height + pitch)
				continue;
			const r = size({ x: nx, y: ny, z: nz });
			if (r > 0) out.push(dot(x, y, r, nz, Math.atan2(ny, nx)));
		}
	}
	return out.join("");
};

const LIT = {
	light: { x: 0, y: -0.45, z: 0.89 },
	from: 0.2,
	pitch: 2 * PITCH,
	dot: { min: PITCH * 0.06, max: PITCH * 0.44 }
};

const shade = ({ x, y, z }: Normal, light: Normal) => {
	const lit = x * light.x + y * light.y + z * light.z;
	return Math.min(1, Math.max(0, (1 - lit - LIT.from) / (1 - LIT.from)));
};

export const litSphere = (
	width: number,
	height: number,
	center: { x: number; y: number },
	radius: number,
	light: Normal = LIT.light
): string =>
	sphere(
		width,
		height,
		center,
		radius,
		(normal) => {
			const t = shade(normal, light);
			return t > 0 ? LIT.dot.min + (LIT.dot.max - LIT.dot.min) * t : 0;
		},
		LIT.pitch
	);
