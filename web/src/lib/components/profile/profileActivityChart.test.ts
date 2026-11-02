import { describe, expect, it } from "vitest";
import {
	ACTIVITY_METRICS,
	groupByRepo,
	layoutActivityChart,
	type ActivityMetric
} from "#lib/components/profile/profileActivityChart.ts";
import type { ActivityRepoRef } from "#lib/components/profile/types.ts";

const values = {
	pulls: [10, 20, 30, 40, 50, 60],
	commits: [600, 500, 400, 300, 200, 100],
	repos: [0, 1, 0, 2, 1, 3],
	issues: [5, 5, 5, 5, 5, 5]
} satisfies Record<ActivityMetric, number[]>;

describe("layoutActivityChart", () => {
	it("fills wide containers and preserves the design's column proportions", () => {
		const layout = layoutActivityChart(values, 1976);

		expect(layout.width).toBe(1976);
		expect(layout.columns.at(-1)!.left + layout.columns.at(-1)!.width).toBe(1976);
		expect(layout.columns[0].width).toBe(292);
		expect(layout.columns.at(-1)!.width).toBe(516);
	});

	it("anchors every metric 12px inside its month column", () => {
		const layout = layoutActivityChart(values, 1976);

		for (const [month, column] of layout.columns.entries()) {
			for (const metric of ACTIVITY_METRICS) {
				expect(layout.points[metric][month].x).toBe(column.left + 12);
			}
		}
	});

	it("keeps a scrollable minimum width and omits the first divider", () => {
		const layout = layoutActivityChart(values, 320);
		const design = layoutActivityChart(values, 720);

		expect(layout.columns[0].width).toBeCloseTo(design.columns[0].width * 1.5);
		expect(layout.columns.at(-1)!.width).toBeCloseTo(design.columns.at(-1)!.width);
		expect(layout.columns[0].width).toBeLessThan(layout.columns.at(-1)!.width);
		expect(layout.columns.at(-1)!.left + layout.columns.at(-1)!.width).toBeCloseTo(
			layout.width
		);
		expect(design.width).toBe(720);
		expect(layout.columns[0].divider).toBe(false);
		expect(layout.columns.slice(1).every((column) => column.divider)).toBe(true);
	});

	it("normalizes every metric independently across the shared plot", () => {
		const layout = layoutActivityChart(values, 988);

		expect(layout.points.pulls[0].y).toBeGreaterThan(layout.points.pulls[5].y);
		expect(layout.points.commits[0].y).toBeLessThan(layout.points.commits[5].y);
	});

	it("keeps every value card legible and bounded by the plot", () => {
		const layout = layoutActivityChart(values, 988);

		for (let month = 0; month < 6; month += 1) {
			const stacked = ACTIVITY_METRICS.map(
				(metric) => layout.points[metric][month].y
			).toSorted((a, b) => a - b);
			for (const [index, y] of stacked.slice(1).entries()) {
				expect(y - stacked[index]).toBeGreaterThanOrEqual(30);
			}
		}

		const flat = layout.points.issues.map((point) => point.y);
		expect(Math.max(...flat) - Math.min(...flat)).toBeLessThanOrEqual(
			30 * (ACTIVITY_METRICS.length - 1)
		);

		for (const metric of ACTIVITY_METRICS) {
			for (const point of layout.points[metric]) {
				expect(point.y).toBeGreaterThanOrEqual(20);
				expect(point.y).toBeLessThanOrEqual(196);
			}
		}
	});

	it("grows with the root font size so the value cards still don't overlap", () => {
		const layout = layoutActivityChart(values, 988, 2);
		const half = layoutActivityChart(values, 494);

		expect(layout.height).toBe(512);
		expect(layout.width).toBeCloseTo(half.width * 2);
		expect(layout.points.commits[2].y).toBeCloseTo(half.points.commits[2].y * 2);
		for (let month = 0; month < 6; month += 1) {
			const stacked = ACTIVITY_METRICS.map(
				(metric) => layout.points[metric][month].y
			).toSorted((a, b) => a - b);
			for (const [index, y] of stacked.slice(1).entries()) {
				expect(y - stacked[index]).toBeGreaterThanOrEqual(60);
			}
		}
		expect(layout.points.pulls[0].x).toBe(layout.columns[0].left + 24);
	});

	it("uses the same points as the visible value anchors and path endpoints", () => {
		const layout = layoutActivityChart(values, 988);

		for (const metric of ACTIVITY_METRICS) {
			const curves = layout.paths[metric].split(" C ").slice(1);
			for (const [index, curve] of curves.entries()) {
				const next = layout.points[metric][index + 1];
				expect(curve).toMatch(new RegExp(`, ${next.x} ${next.y}( L|$)`));
			}
		}
	});

	it("separates each column's metrics from top to bottom", () => {
		const layout = layoutActivityChart(values, 988);

		for (let month = 0; month < 6; month += 1) {
			const byY = ACTIVITY_METRICS.toSorted(
				(a, b) => layout.points[a][month].y - layout.points[b][month].y
			);
			for (const [index, metric] of byY.slice(1).entries()) {
				expect(layout.points[metric][month].y).toBeGreaterThan(
					layout.points[byY[index]][month].y
				);
			}
		}
	});

	it("runs each metric from the left edge to the right edge", () => {
		const layout = layoutActivityChart(values, 988);

		for (const metric of ACTIVITY_METRICS) {
			const first = layout.points[metric][0];
			const last = layout.points[metric].at(-1)!;
			expect(layout.paths[metric]).toMatch(
				new RegExp(`^M 0 ${first.y} L ${first.x} ${first.y} C`)
			);
			expect(layout.paths[metric]).toMatch(new RegExp(`L 988 ${last.y}$`));
		}
	});
});

describe("groupByRepo", () => {
	it("groups items per repo, busiest repo first, keeping item order", () => {
		const core: ActivityRepoRef = {
			repoDid: "did:plc:core",
			ownerDid: "did:plc:tangled",
			ownerHandle: "tangled.org",
			name: "core"
		};
		const hop: ActivityRepoRef = {
			repoDid: "did:plc:hop",
			ownerDid: "did:plc:eti",
			ownerHandle: "eti.tf",
			name: "hop"
		};
		const items = [
			{ id: 1, repo: hop },
			{ id: 2, repo: core },
			{ id: 3, repo: core }
		];

		expect(groupByRepo(items)).toEqual([
			{ repo: core, items: [items[1], items[2]] },
			{ repo: hop, items: [items[0]] }
		]);
	});
});
