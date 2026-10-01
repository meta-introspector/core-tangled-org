import { geoDistance, geoInterpolate, geoOrthographic } from "d3-geo";

export interface GlobePoint {
	lat: number;
	lon: number;
}

export interface Projected {
	x: number;
	y: number;
	depth: number;
}

const EARTH_KM = 6371;
const LIMB = 1 - 1e-9;

export const deg = (r: number) => (r * 180) / Math.PI;
const lonLat = ({ lat, lon }: GlobePoint): [number, number] => [lon, lat];

const facing = (phi: number, theta: number): GlobePoint => ({
	lon: -90 - deg(phi),
	lat: deg(theta)
});

const orthographic = (phi: number, theta: number) =>
	geoOrthographic()
		.scale(1)
		.translate([0, 0])
		.clipAngle(null)
		.rotate([90 + deg(phi), -deg(theta)]);

export const project = (point: GlobePoint, phi: number, theta: number): Projected => {
	const [x, y] = orthographic(phi, theta)(lonLat(point))!;
	return { x, y, depth: Math.cos(geoDistance(lonLat(point), lonLat(facing(phi, theta)))) };
};

export const unproject = (x: number, y: number, phi: number, theta: number): GlobePoint => {
	const r = Math.hypot(x, y);
	const k = r > LIMB ? LIMB / r : 1;
	const [lon, lat] = orthographic(phi, theta).invert!([x * k, y * k])!;
	return { lat, lon };
};

export const distanceKm = (a: GlobePoint, b: GlobePoint) =>
	geoDistance(lonLat(a), lonLat(b)) * EARTH_KM;

export const pingMs = (km: number) => Math.round(4 + (km * 2 * 1.5) / 200);

export const along = (a: GlobePoint, b: GlobePoint, t: number): GlobePoint => {
	const [lon, lat] = geoInterpolate(lonLat(a), lonLat(b))(t);
	return { lat, lon };
};
