import { describe, expect, it } from "vitest";
import {
	FILL,
	activityLevel,
	layoutPunchcard,
	punchcardMonths,
	type PunchcardMonth
} from "#lib/components/profile/profileActivityPunchcard.ts";
import type {
	ProfileActivityData,
	ProfileActivityDay,
	ProfileActivityMonth
} from "#lib/components/profile/types.ts";

const month = (monthsAgo: number, days: ProfileActivityDay[]): ProfileActivityMonth => ({
	monthsAgo,
	commits: days.reduce((sum, day) => sum + day.commits, 0),
	repos: [],
	issues: [],
	pulls: [],
	days
});

const day = (value: number, counts: Partial<Omit<ProfileActivityDay, "day">>) => ({
	day: value,
	commits: 0,
	repos: 0,
	issues: 0,
	pulls: 0,
	...counts
});

const activity = (months: ProfileActivityMonth[]): ProfileActivityData => ({
	months,
	truncated: false
});

const iso = (date: Date) => date.toISOString().slice(0, 10);

describe("punchcardMonths", () => {
	it("lays out the last six UTC months day by day, across a year boundary", () => {
		const months = punchcardMonths(activity([]), new Date("2026-02-10T23:30:00-05:00"));

		expect(months.map((each) => each.monthsAgo)).toEqual([5, 4, 3, 2, 1, 0]);
		expect(months.map((each) => iso(each.start))).toEqual([
			"2025-09-01",
			"2025-10-01",
			"2025-11-01",
			"2025-12-01",
			"2026-01-01",
			"2026-02-01"
		]);
		expect(months.map((each) => each.days.length)).toEqual([30, 31, 30, 31, 31, 28]);
		expect(iso(months[5].days.at(-1)!.date)).toBe("2026-02-28");
	});

	it("gives a leap february its 29th", () => {
		const months = punchcardMonths(activity([]), new Date("2028-03-01T00:00:00Z"));
		expect(months[4].days.length).toBe(29);
	});

	it("puts each day's counts on its date and leaves the rest empty", () => {
		const months = punchcardMonths(
			activity([
				month(0, [day(3, { commits: 4, pulls: 1 })]),
				month(2, [day(31, { issues: 2, repos: 1 })])
			]),
			new Date("2026-10-15T12:00:00Z")
		);

		expect(months[5].days[2]).toMatchObject({ commits: 4, pulls: 1, issues: 0, repos: 0 });
		expect(iso(months[5].days[2].date)).toBe("2026-10-03");
		expect(months[3].days[30]).toMatchObject({ issues: 2, repos: 1, commits: 0 });
		expect(iso(months[3].days[30].date)).toBe("2026-08-31");
		const filled = months.flatMap((each) =>
			each.days.filter((each) => each.commits + each.pulls + each.issues + each.repos > 0)
		);
		expect(filled.length).toBe(2);
	});

	it("marks the days after today as future, today included as past", () => {
		const months = punchcardMonths(activity([]), new Date("2026-10-15T23:59:59Z"));
		const october = months[5].days;

		expect(october[14].future).toBe(false);
		expect(october[15].future).toBe(true);
		expect(october.filter((each) => each.future).length).toBe(16);
		expect(months.slice(0, 5).every((each) => each.days.every((d) => !d.future))).toBe(true);
	});
});

describe("activityLevel", () => {
	it("grades days like forgejo: three linear steps up to four fifths of the busiest day", () => {
		expect(activityLevel(0, 30)).toBe(0);
		expect([1, 8, 9, 16, 17, 23, 24, 30].map((score) => activityLevel(score, 30))).toEqual([
			1, 1, 2, 2, 3, 3, 4, 4
		]);
		expect(activityLevel(1, 1)).toBe(4);
	});

	it("keeps a typical 20-commit day well below the top on a 30-commit busiest day", () => {
		expect(activityLevel(20, 30)).toBe(3);
		expect(activityLevel(12, 30)).toBe(2);
	});
});

describe("layoutPunchcard", () => {
	const now = new Date("2026-10-15T12:00:00Z");
	const busy = punchcardMonths(
		activity([
			month(0, [day(1, { commits: 40 }), day(12, { commits: 900 })]),
			month(3, [day(10, { commits: 1 }), day(11, { pulls: 2, commits: 2 })])
		]),
		now
	);

	it("splits the width into six equal columns and never shrinks below 720px", () => {
		for (const width of [320, 720, 1400]) {
			const layout = layoutPunchcard(busy, width);
			expect(layout.width).toBe(Math.max(720, width));
			expect(layout.columns.map((column) => column.width)).toEqual(
				Array(6).fill(layout.width / 6)
			);
			expect(layout.columns.at(-1)!.left + layout.columns.at(-1)!.width).toBe(layout.width);
			expect(layout.columns.map((column) => column.divider)).toEqual([
				false,
				true,
				true,
				true,
				true,
				true
			]);
		}
	});

	it("keeps every dot inside its month column and the plot area", () => {
		const layout = layoutPunchcard(busy, 982);
		for (const [index, dots] of layout.dots.entries()) {
			const column = layout.columns[index];
			for (const dot of dots) {
				expect(dot.cx - dot.hit).toBeGreaterThanOrEqual(column.left);
				expect(dot.cx + dot.hit).toBeLessThanOrEqual(column.left + column.width);
				expect(dot.cy + dot.r).toBeLessThanOrEqual(layout.height - 44);
				expect(dot.cy - dot.hit).toBeGreaterThanOrEqual(0);
			}
		}
	});

	it("pads the largest dots 16px from the column's top and sides", () => {
		for (const width of [320, 982, 1400, 2400, 6000]) {
			const layout = layoutPunchcard(busy, width);
			const largest = Math.max(...layout.dots.flat().map((dot) => dot.r));
			for (const [index, dots] of layout.dots.entries()) {
				const column = layout.columns[index];
				const xs = dots.map((dot) => dot.cx);
				expect(Math.min(...xs) - largest - column.left).toBeCloseTo(16);
				expect(Math.min(...dots.map((dot) => dot.cy)) - largest).toBeCloseTo(16);
				if (dots.length >= 28) {
					expect(column.left + column.width - Math.max(...xs) - largest).toBeCloseTo(16);
				}
				expect(Math.max(...dots.map((dot) => dot.cy + largest))).toBeLessThanOrEqual(
					layout.height - 44 + 1e-9
				);
			}
		}
	});

	it("stretches the rows into their share of the spare height above the labels", () => {
		for (const width of [320, 982, 1400, 2400]) {
			const layout = layoutPunchcard(busy, width);
			const october = layout.dots[5];
			const largest = Math.max(...layout.dots.flat().map((dot) => dot.r));
			const rows = [...new Set(october.map((dot) => dot.cy))];
			const columns = [...new Set(october.map((dot) => dot.cx))];
			const rowSpacing = rows[1] - rows[0];
			const spacing = columns[1] - columns[0];
			const gap = layout.height - 44 - (rows.at(-1)! + largest);
			const spare = gap + (rowSpacing - spacing) * (rows.length - 1);
			expect(rowSpacing).toBeGreaterThanOrEqual(spacing - 1e-9);
			expect(gap).toBeCloseTo(spare * (1 - FILL));
		}
	});

	it("places the same day of every month at the same spot in its column", () => {
		const layout = layoutPunchcard(busy, 982);
		for (const [index, dots] of layout.dots.entries()) {
			const first = layout.dots[0];
			for (const [dayIndex, dot] of dots.slice(0, first.length).entries()) {
				expect(dot.cx - layout.columns[index].left).toBeCloseTo(
					first[dayIndex].cx - layout.columns[0].left
				);
				expect(dot.cy).toBeCloseTo(first[dayIndex].cy);
			}
		}
	});

	it("sizes and shades each day by its activity relative to the busiest day", () => {
		const layout = layoutPunchcard(busy, 982);
		const october = layout.dots[5];
		const august = layout.dots[2];
		const busiest = october[11];
		const empty = october[1];

		expect(busiest.r).toBe(Math.max(...layout.dots.flat().map((dot) => dot.r)));
		expect(busiest.r).toBeLessThanOrEqual(6);
		expect(busiest.opacity).toBe(1);
		expect(busiest.active).toBe(true);
		expect(empty.active).toBe(false);
		expect(empty.r).toBeCloseTo(busiest.r * 0.4);
		expect(empty.opacity).toBe(0.1);
		expect(october[0].r).toBeLessThan(busiest.r);
		expect(october[0].r).toBeGreaterThan(empty.r);
		expect(august[10].r).toBe(august[9].r);
	});

	it("draws future days like empty ones and leaves them out of the busiest day", () => {
		const skewed: PunchcardMonth[] = busy.map((each, index) =>
			index === 5
				? {
						...each,
						days: each.days.map((d, dayIndex) =>
							dayIndex === 25 ? { ...d, commits: 100_000 } : d
						)
					}
				: each
		);
		const layout = layoutPunchcard(skewed, 982);
		const future = layout.dots[5][25];

		expect(future.day.future).toBe(true);
		expect(future.active).toBe(false);
		expect(future.opacity).toBe(0.1);
		expect(future.r).toBeCloseTo(layout.dots[5][1].r);
		expect(layout.dots[5][11].opacity).toBe(1);
	});

	it("never leaves a lone dot on the last row of a month", () => {
		for (let month = 0; month < 48; month++) {
			const months = punchcardMonths(activity([]), new Date(Date.UTC(2026, month, 15)));
			for (const width of [320, 982, 1400, 2400]) {
				const layout = layoutPunchcard(months, width);
				for (const dots of layout.dots) {
					const lastRow = dots.filter((dot) => dot.cy === dots.at(-1)!.cy);
					expect(lastRow.length === 1 && dots.length > 1).toBe(false);
				}
			}
		}
	});

	it("draws a punchcard with no activity as empty dots", () => {
		const layout = layoutPunchcard(punchcardMonths(activity([]), now), 982);
		expect(layout.dots.flat().every((dot) => !dot.active)).toBe(true);
	});
});
