export function toLines(description?: string | string[]): string[] {
	if (description === undefined) return [];
	return Array.isArray(description) ? description : [description];
}
