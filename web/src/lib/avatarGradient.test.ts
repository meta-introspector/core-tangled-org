import { describe, expect, it } from "vitest";
import { gradientCss, gradientFor, hashString } from "#lib/avatarGradient.ts";

const dids = [
	"did:plc:7ztawo7fm3lhsiggwoqa36y3",
	"did:plc:mpyoufk5zobjcq2ogucxy2o7",
	"did:web:example.com",
	"did:web:spindle.next-dev.tangled.org"
];

describe("gradientFor", () => {
	it("gives the same gradient for the same did", () => {
		for (const did of dids) expect(gradientFor(did)).toEqual(gradientFor(did));
	});

	it("gives did:plc and did:web alike a different gradient each", () => {
		expect(new Set(dids.map((did) => gradientCss(did))).size).toBe(dids.length);
	});

	it("hashes a known string to a known value", () => {
		expect(hashString("")).toBe(2166136261);
		expect(hashString("a")).toBe(3826002220);
	});

	it.each(dids)("keeps the stops of %s ordered in 3 to 5 steps from 0 to 100", (did) => {
		const { stops } = gradientFor(did);
		expect(stops.length).toBeGreaterThanOrEqual(3);
		expect(stops.length).toBeLessThanOrEqual(5);
		expect(stops[0].offset).toBe(0);
		expect(stops.at(-1)?.offset).toBe(100);
		expect(stops.map((s) => s.offset)).toEqual(
			[...stops.map((s) => s.offset)].sort((a, b) => a - b)
		);
	});
});

describe("gradientCss", () => {
	it.each(dids)("is a radial glow over a linear gradient for %s", (did) => {
		expect(gradientCss(did)).toMatch(
			/^radial-gradient\(\d+(\.\d+)?% \d+(\.\d+)?% at [\d.]+% [\d.]+%, rgb\(\d+ \d+ \d+ \/ [\d.]+\), rgb\(\d+ \d+ \d+ \/ 0\)\), linear-gradient\(\d+deg, (#[0-9a-f]{6} -?[\d.]+%(, )?)+\)$/
		);
	});

	it("stretches the stops so they span the corners like the svg", () => {
		const css = gradientCss(dids[0]);
		const stops = [...css.matchAll(/#[0-9a-f]{6} (-?[\d.]+)%/g)].map((m) => Number(m[1]));
		expect(stops[0]).toBeLessThan(0);
		expect(stops.at(-1)).toBeGreaterThan(100);
	});
});
