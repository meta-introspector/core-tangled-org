import { describe, expect, it } from "vitest";
import { along, distanceKm, pingMs, project, unproject } from "#lib/components/home/globe.ts";

describe("project", () => {
	it("faces longitude -90 toward the viewer before any turn, as cobe does", () => {
		const p = project({ lat: 0, lon: -90 }, 0, 0);
		expect(p.x).toBeCloseTo(0);
		expect(p.y).toBeCloseTo(0);
		expect(p.depth).toBeCloseTo(1);
	});

	it("turns the far side away", () => {
		expect(project({ lat: 0, lon: 90 }, 0, 0).depth).toBeCloseTo(-1);
	});

	it("tips the north pole toward the top", () => {
		expect(project({ lat: 90, lon: 0 }, 0, 0.3).y).toBeLessThan(0);
	});
});

describe("unproject", () => {
	it("round-trips a visible point", () => {
		const point = { lat: 35.7, lon: 139.7 };
		const [phi, theta] = [2.1, 0.28];
		const p = project(point, phi, theta);
		expect(p.depth).toBeGreaterThan(0);
		const back = unproject(p.x, p.y, phi, theta);
		expect(back.lat).toBeCloseTo(point.lat);
		expect(back.lon).toBeCloseTo(point.lon);
	});

	it("pins a point off the disc to the limb", () => {
		const back = unproject(3, 0, 0, 0);
		expect(back.lat).toBeCloseTo(0);
		expect(project(back, 0, 0).depth).toBeCloseTo(0);
	});
});

describe("along", () => {
	it("walks the great circle between two points", () => {
		const mid = along({ lat: 0, lon: 0 }, { lat: 0, lon: 90 }, 0.5);
		expect(mid.lat).toBeCloseTo(0);
		expect(mid.lon).toBeCloseTo(45);
		expect(along({ lat: 0, lon: 0 }, { lat: 0, lon: 90 }, 1).lon).toBeCloseTo(90);
	});
});

describe("pingMs", () => {
	it("grows with distance, from a few ms next door to a few hundred across the world", () => {
		const oslo = { lat: 59.9, lon: 10.7 };
		const wellington = { lat: -41.3, lon: 174.8 };
		expect(pingMs(0)).toBe(4);
		const far = pingMs(distanceKm(oslo, wellington));
		expect(far).toBeGreaterThan(200);
		expect(far).toBeLessThan(300);
	});
});
