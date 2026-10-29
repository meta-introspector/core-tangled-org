import type { ProfileActivityData, ProfileActivityDay } from "#lib/components/profile/types.ts";

export const PUNCHCARD_MONTHS = 6;

const MIN_WIDTH = 720;
export const PUNCHCARD_HEIGHT = 256;
const PADDING = 16;
const LABEL_SPACE = 44;
const LONGEST_MONTH = 31;
const MAX_RADIUS = 6;
const RADIUS_SHARE = 0.3;
export const FILL = 1 / 3;

export interface PunchcardDay extends Omit<ProfileActivityDay, "day"> {
	date: Date;
	future: boolean;
}

export interface PunchcardMonth {
	monthsAgo: number;
	start: Date;
	days: PunchcardDay[];
}

export interface PunchcardColumn {
	left: number;
	width: number;
	divider: boolean;
}

export interface PunchcardDot {
	day: PunchcardDay;
	cx: number;
	cy: number;
	r: number;
	hit: number;
	active: boolean;
	opacity: number;
}

export interface PunchcardLayout {
	width: number;
	height: number;
	columns: PunchcardColumn[];
	dots: PunchcardDot[][];
}

export const ACTIVITY_LEVELS = 4;

export const activityScore = (day: Omit<ProfileActivityDay, "day">) =>
	day.commits + day.pulls + day.issues + day.repos;

export const activityLevel = (score: number, busiest: number) => {
	if (score <= 0) return 0;
	const top = Math.ceil((busiest * 4) / 5);
	return score >= top ? ACTIVITY_LEVELS : Math.ceil(((ACTIVITY_LEVELS - 1) * score) / top);
};

export const punchcardMonths = (activity: ProfileActivityData, now: Date): PunchcardMonth[] => {
	const year = now.getUTCFullYear();
	const today = Date.UTC(year, now.getUTCMonth(), now.getUTCDate());
	return Array.from({ length: PUNCHCARD_MONTHS }, (_, index) => {
		const monthsAgo = PUNCHCARD_MONTHS - 1 - index;
		const month = now.getUTCMonth() - monthsAgo;
		const length = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
		const counts = new Map(
			activity.months
				.find((each) => each.monthsAgo === monthsAgo)
				?.days.map((day) => [day.day, day])
		);
		return {
			monthsAgo,
			start: new Date(Date.UTC(year, month, 1)),
			days: Array.from({ length }, (_, offset) => {
				const date = new Date(Date.UTC(year, month, offset + 1));
				const day = counts.get(offset + 1);
				return {
					date,
					commits: day?.commits ?? 0,
					repos: day?.repos ?? 0,
					issues: day?.issues ?? 0,
					pulls: day?.pulls ?? 0,
					future: date.getTime() > today
				};
			})
		};
	});
};

export const layoutPunchcard = (
	months: PunchcardMonth[],
	availableWidth: number
): PunchcardLayout => {
	const width = Math.max(MIN_WIDTH, availableWidth);
	const columnWidth = width / months.length;
	const columns = months.map((_, index) => ({
		left: index * columnWidth,
		width: columnWidth,
		divider: index > 0
	}));

	const bottom = PUNCHCARD_HEIGHT - LABEL_SPACE;
	const span = columnWidth - 2 * PADDING;
	const spacingOf = (count: number) => {
		if (count === 1) return { spacing: span, radius: Math.min(MAX_RADIUS, span / 2) };
		const full = (span - 2 * MAX_RADIUS) / (count - 1);
		if (full * RADIUS_SHARE >= MAX_RADIUS) return { spacing: full, radius: MAX_RADIUS };
		const spacing = span / (count - 1 + 2 * RADIUS_SHARE);
		return { spacing, radius: spacing * RADIUS_SHARE };
	};
	let grid = { columns: LONGEST_MONTH, ...spacingOf(LONGEST_MONTH) };
	for (let count = 1; count < LONGEST_MONTH; count++) {
		if (months.some((month) => month.days.length % count === 1)) continue;
		const { spacing, radius } = spacingOf(count);
		const height = 2 * radius + (Math.ceil(LONGEST_MONTH / count) - 1) * spacing;
		if (PADDING + height <= bottom && spacing > grid.spacing) {
			grid = { columns: count, spacing, radius };
		}
	}
	const largest = grid.radius;
	const origin = PADDING + largest;
	const rows = Math.ceil(LONGEST_MONTH / grid.columns);
	const free = bottom - PADDING - 2 * largest - (rows - 1) * grid.spacing;
	const rowSpacing = rows > 1 ? grid.spacing + (free * FILL) / (rows - 1) : grid.spacing;
	const busiest = Math.max(
		1,
		...months.flatMap((month) => month.days.filter((day) => !day.future).map(activityScore))
	);

	return {
		width,
		height: PUNCHCARD_HEIGHT,
		columns,
		dots: months.map((month, monthIndex) =>
			month.days.map((day, index) => {
				const score = day.future ? 0 : activityScore(day);
				const intensity = activityLevel(score, busiest) / ACTIVITY_LEVELS;
				return {
					day,
					cx: columns[monthIndex].left + origin + grid.spacing * (index % grid.columns),
					cy: origin + rowSpacing * Math.floor(index / grid.columns),
					r: score === 0 ? largest * 0.4 : largest * (0.45 + 0.55 * intensity),
					hit: Math.min(grid.spacing / 2, PADDING + largest),
					active: score > 0,
					opacity: score === 0 ? 0.1 : 0.3 + 0.7 * intensity
				};
			})
		)
	};
};
