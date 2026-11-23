export const monthStart = (monthsAgo: number) => {
	const now = new Date();
	return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - monthsAgo, 1));
};

export const formatMonth = (monthsAgo: number, options: Intl.DateTimeFormatOptions) =>
	new Intl.DateTimeFormat("en", { ...options, timeZone: "UTC" }).format(monthStart(monthsAgo));
