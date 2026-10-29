import type { ProfileActivityDay } from "#lib/components/profile/types.ts";

export interface ActivityTotals {
	commits: number;
	repos: number;
	issues: number;
	pulls: number;
}

const seeded = (seed: number) => () => {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

export const activityDays = (
	totals: ActivityTotals,
	monthsAgo: number,
	now = new Date()
): ProfileActivityDay[] => {
	const random = seeded(monthsAgo + 1);
	const year = now.getUTCFullYear();
	const month = now.getUTCMonth() - monthsAgo;
	const length =
		monthsAgo === 0 ? now.getUTCDate() : new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
	const days = Array.from({ length }, (_, index) => ({
		day: index + 1,
		commits: 0,
		repos: 0,
		issues: 0,
		pulls: 0
	}));
	const picked = days.filter(() => random() < 0.65);
	const active = picked.length > 0 ? picked : [days[length - 1]];
	const weights = active.map(() => random() ** 2 + 0.05);
	const weight = weights.reduce((sum, each) => sum + each, 0);
	let left = totals.commits;
	for (const [index, day] of active.entries()) {
		const share =
			index === active.length - 1
				? left
				: Math.min(left, Math.round((totals.commits * weights[index]) / weight));
		day.commits = share;
		left -= share;
	}
	for (const key of ["repos", "issues", "pulls"] as const) {
		for (let count = 0; count < totals[key]; count++) {
			active[Math.floor(random() * active.length)][key] += 1;
		}
	}
	return days.filter((day) => day.commits + day.repos + day.issues + day.pulls > 0);
};

export const developerDays = (monthsAgo: number, now = new Date()): ProfileActivityDay[] => {
	const random = seeded(97 + monthsAgo * 13);
	const year = now.getUTCFullYear();
	const month = now.getUTCMonth() - monthsAgo;
	const length =
		monthsAgo === 0 ? now.getUTCDate() : new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
	const vacation = monthsAgo === 3 ? [11, 19] : [0, 0];
	const crunch = monthsAgo === 1 ? [6, 17] : [0, 0];
	const days: ProfileActivityDay[] = [];
	for (let day = 1; day <= length; day++) {
		const weekday = new Date(Date.UTC(year, month, day)).getUTCDay();
		const weekend = weekday === 0 || weekday === 6;
		if (day >= vacation[0] && day <= vacation[1]) continue;
		if (random() > (weekend ? 0.25 : 0.85)) continue;
		const rate = (weekend ? 1.5 : 5) * (day >= crunch[0] && day <= crunch[1] ? 2.5 : 1);
		const spree = random() < 0.05 ? 4 : 1;
		const pulls = weekend ? 0 : random() < 0.04 ? 2 : random() < 0.18 ? 1 : 0;
		const issues = random() < 0.1 ? 1 : 0;
		const repos = random() < 0.02 ? 1 : 0;
		days.push({
			day,
			commits: Math.round(-Math.log(1 - random()) * rate * spree),
			repos,
			issues,
			pulls
		});
	}
	return days.filter((day) => day.commits + day.repos + day.issues + day.pulls > 0);
};
