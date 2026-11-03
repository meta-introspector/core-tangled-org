export const activityDate = (monthsAgo: number, index: number): string => {
	const now = new Date();
	const date = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - monthsAgo, 1, 12));
	const day = 2 + ((index * 5) % 26);
	date.setUTCDate(monthsAgo === 0 ? Math.min(day, now.getUTCDate()) : day);
	return date.toISOString();
};
