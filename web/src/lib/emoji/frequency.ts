export interface Use {
	char: string;
	count: number;
	at: number;
}

// two weeks: long enough that the emoji you reach for every sprint stay put, short enough that
// the burst you sent during one release week does not own the row a month later
const HALF_LIFE_MS = 14 * 24 * 60 * 60 * 1000;

const score = (use: Use, now: number) => use.count * Math.pow(2, -(now - use.at) / HALF_LIFE_MS);

/** The row above the sections: your own emoji first, ranked by frecency, then as many of the
 *  defaults as there is room for. A viewer with no history sees exactly the defaults, and every
 *  pick after that pushes one of them down rather than replacing the row outright. */
export function rankFrequent(
	uses: Use[],
	fallback: string[],
	limit: number,
	now = Date.now()
): string[] {
	const ranked = [...uses].sort((a, b) => score(b, now) - score(a, now)).map((use) => use.char);

	const row: string[] = [];
	for (const char of [...ranked, ...fallback]) {
		if (row.length === limit) break;
		if (!row.includes(char)) row.push(char);
	}
	return row;
}
