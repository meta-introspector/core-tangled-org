import { describe, expect, it } from "vitest";
import {
	join,
	lengthAtY,
	polyline,
	ribbon,
	sample,
	straight
} from "#lib/components/landing/thread/geometry.ts";

describe("sample", () => {
	it("walks a straight line at an even step", () => {
		const line = sample([
			[0, 0],
			[0, 10]
		]);
		expect(line.total).toBeCloseTo(10);
		expect(line.pts).toHaveLength(6);
		expect(line.len).toEqual([0, 2, 4, 6, 8, 10]);
	});

	it("passes through every point it was given", () => {
		const line = sample([
			[0, 0],
			[40, 30],
			[0, 80]
		]);
		const near = (x: number, y: number) =>
			line.pts.some(([px, py]) => Math.hypot(px - x, py - y) < 1.5);
		expect(near(40, 30)).toBe(true);
		expect(near(0, 80)).toBe(true);
	});
});

describe("join", () => {
	it("runs the lengths on and drops the shared point", () => {
		const a = straight([0, 0], [0, 4]);
		const b = straight([0, 4], [0, 10]);
		const line = join(a, b);
		expect(line.total).toBeCloseTo(10);
		expect(line.len.at(-1)).toBeCloseTo(10);
		expect(new Set(line.pts.map(([, y]) => y)).size).toBe(line.pts.length);
	});
});

describe("lengthAtY", () => {
	it("maps a height on a vertical run to its length", () => {
		const line = straight([0, 100], [0, 300]);
		expect(lengthAtY(line, 50)).toBe(0);
		expect(lengthAtY(line, 200)).toBeCloseTo(100);
		expect(lengthAtY(line, 400)).toBeCloseTo(200);
	});

	it("only ever draws more as the page scrolls past a curl", () => {
		// down, back up, and down again
		const line = sample([
			[0, 0],
			[0, 60],
			[30, 40],
			[60, 80],
			[60, 160]
		]);
		let last = 0;
		for (let y = 0; y <= 170; y += 5) {
			const len = lengthAtY(line, y);
			expect(len).toBeGreaterThanOrEqual(last);
			last = len;
		}
		expect(last).toBeCloseTo(line.total);
	});
});

describe("ribbon", () => {
	const line = straight([0, 0], [0, 200]);

	it("is a closed outline, out along one edge and back along the other", () => {
		const d = ribbon(line);
		expect(d.startsWith("M")).toBe(true);
		expect(d.endsWith("Z")).toBe(true);
		expect(d.split("L")).toHaveLength(line.pts.length * 2);
	});

	it("stays within its width plus the swell and fray", () => {
		const xs = [...ribbon(line, { width: 2 }).matchAll(/(-?[\d.]+) -?[\d.]+/g)].map((m) =>
			Math.abs(Number(m[1]))
		);
		expect(Math.max(...xs)).toBeLessThan(1 * 1.16 + 0.08 + 1e-6);
	});

	it("is the same brush for the same seed, and another for another", () => {
		expect(ribbon(line, { seed: 3 })).toBe(ribbon(line, { seed: 3 }));
		expect(ribbon(line, { seed: 3 })).not.toBe(ribbon(line, { seed: 4 }));
	});
});

describe("polyline", () => {
	const to = polyline(straight([0, 0], [0, 4]));

	it("draws the samples as one path", () => {
		expect(to(4)).toBe("M0 0L0 2L0 4");
		expect(to(10)).toBe("M0 0L0 2L0 4");
	});

	it("cuts off at the drawn length, between samples", () => {
		expect(to(3)).toBe("M0 0L0 2L0 3");
		expect(to(2)).toBe("M0 0L0 2");
		expect(to(0.5)).toBe("M0 0L0 0.5");
	});

	it("draws nothing before it starts", () => {
		expect(to(0)).toBe("");
	});
});
