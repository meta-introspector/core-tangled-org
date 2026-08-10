import { describe, it, expect } from "vitest";
import { rankFrequent, type Use } from "./frequency";

const NOW = Date.UTC(2026, 0, 30);
const DAY = 24 * 60 * 60 * 1000;
const daysAgo = (days: number) => NOW - days * DAY;

const defaults = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"];
const rank = (uses: Use[], limit = 9) => rankFrequent(uses, defaults, limit, NOW);

describe("rankFrequent", () => {
	it("shows the defaults to someone with no history", () => {
		expect(rank([])).toEqual(defaults);
	});

	it("puts a used emoji ahead of the defaults", () => {
		expect(rank([{ char: "🦀", count: 1, at: daysAgo(0) }])[0]).toBe("🦀");
	});

	it("never repeats an emoji that is also a default", () => {
		const row = rank([{ char: "🎉", count: 5, at: daysAgo(1) }]);
		expect(row.filter((char) => char === "🎉")).toHaveLength(1);
		expect(row[0]).toBe("🎉");
	});

	it("ranks by count when two emoji are equally recent", () => {
		const row = rank([
			{ char: "🦀", count: 2, at: daysAgo(1) },
			{ char: "🐱", count: 9, at: daysAgo(1) }
		]);
		expect(row.slice(0, 2)).toEqual(["🐱", "🦀"]);
	});

	it("decays an old burst behind a smaller recent habit", () => {
		// 12 picks two months ago lose to 4 picks today: roughly four half-lives of decay
		const row = rank([
			{ char: "🦀", count: 12, at: daysAgo(60) },
			{ char: "🐱", count: 4, at: daysAgo(0) }
		]);
		expect(row.slice(0, 2)).toEqual(["🐱", "🦀"]);
	});

	it("keeps a long-standing habit ahead of a single recent pick", () => {
		const row = rank([
			{ char: "🦀", count: 20, at: daysAgo(3) },
			{ char: "🐱", count: 1, at: daysAgo(0) }
		]);
		expect(row.slice(0, 2)).toEqual(["🦀", "🐱"]);
	});

	it("fills the row up to the limit and no further", () => {
		const uses = ["🦀", "🐱", "🌱"].map((char) => ({ char, count: 3, at: daysAgo(1) }));
		expect(rank(uses, 9)).toHaveLength(9);
		expect(rank(uses, 4)).toEqual(["🦀", "🐱", "🌱", "👍"]);
	});

	it("drops the defaults entirely once history fills the row", () => {
		const uses = ["🦀", "🐱", "🌱", "🔥"].map((char) => ({ char, count: 3, at: daysAgo(1) }));
		expect(rank(uses, 4)).toEqual(["🦀", "🐱", "🌱", "🔥"]);
	});
});
