export const retryAfterMs = (value: string | null): number | undefined => {
	if (!value) return;
	if (/^\d+$/.test(value)) return Number(value) * 1000;
	const date = new Date(value);
	if (Number.isFinite(date.getTime()) && date.toUTCString() === value)
		return Math.max(0, date.getTime() - Date.now());
};
