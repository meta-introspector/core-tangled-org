import { describe, expect, it } from "vitest";
import {
	diffLineAnchor,
	diffLineSpan,
	lineAnchor,
	lineNumbers,
	parseDiffLineAnchor,
	parseLineAnchor
} from "#lib/components/repo/lineAnchor.ts";

describe("parseLineAnchor", () => {
	it("reads one line and a range", () => {
		expect(parseLineAnchor("#L12")).toEqual({ start: 12, end: 12 });
		expect(parseLineAnchor("#L12-20")).toEqual({ start: 12, end: 20 });
		expect(parseLineAnchor("#L12-L20")).toEqual({ start: 12, end: 20 });
	});

	it("orders a backwards range", () => {
		expect(parseLineAnchor("#L20-12")).toEqual({ start: 12, end: 20 });
	});

	it("ignores anything else", () => {
		expect(parseLineAnchor("")).toBeNull();
		expect(parseLineAnchor("#L0")).toBeNull();
		expect(parseLineAnchor("#readme")).toBeNull();
		expect(parseLineAnchor("#L12-")).toBeNull();
	});
});

describe("lineAnchor", () => {
	it("writes one line and a range", () => {
		expect(lineAnchor({ start: 7, end: 7 })).toBe("#L7");
		expect(lineAnchor({ start: 20, end: 12 })).toBe("#L12-20");
		expect(lineAnchor(null)).toBe("");
	});
});

describe("parseDiffLineAnchor", () => {
	it("reads either side", () => {
		expect(parseDiffLineAnchor("R12")).toEqual({ start: 12, end: 12, side: "additions" });
		expect(parseDiffLineAnchor("L4-9")).toEqual({ start: 4, end: 9, side: "deletions" });
		expect(parseDiffLineAnchor("R20-R12")).toEqual({ start: 12, end: 20, side: "additions" });
	});

	it("keeps a range across sides in order", () => {
		expect(parseDiffLineAnchor("L5-R9")).toEqual({
			start: 5,
			side: "deletions",
			end: 9,
			endSide: "additions"
		});
	});

	it("ignores anything else", () => {
		expect(parseDiffLineAnchor("")).toBeNull();
		expect(parseDiffLineAnchor("R0")).toBeNull();
		expect(parseDiffLineAnchor("12")).toBeNull();
		expect(parseDiffLineAnchor("X3")).toBeNull();
	});
});

describe("diffLineAnchor", () => {
	it("writes one side", () => {
		expect(diffLineAnchor({ start: 7, end: 7, side: "additions" })).toBe("R7");
		expect(diffLineAnchor({ start: 7, end: 7 })).toBe("R7");
		expect(diffLineAnchor({ start: 9, end: 4, side: "deletions" })).toBe("L4-9");
	});

	it("writes across sides", () => {
		expect(diffLineAnchor({ start: 5, side: "deletions", end: 9, endSide: "additions" })).toBe(
			"L5-R9"
		);
	});

	it("round trips", () => {
		for (const anchor of ["R1", "L3-8", "L5-R9", "R9-L5"]) {
			const range = parseDiffLineAnchor(anchor);
			expect(range && diffLineAnchor(range)).toBe(anchor);
		}
	});
});

describe("diffLineSpan", () => {
	it("names both sides and orders one side", () => {
		expect(diffLineSpan({ start: 9, end: 4 })).toEqual({
			start: 4,
			end: 9,
			side: "additions",
			endSide: "additions"
		});
	});

	it("keeps a range across sides as made", () => {
		expect(diffLineSpan({ start: 9, side: "additions", end: 5, endSide: "deletions" })).toEqual(
			{
				start: 9,
				end: 5,
				side: "additions",
				endSide: "deletions"
			}
		);
	});
});

describe("lineNumbers", () => {
	it("writes one line or a range", () => {
		expect(lineNumbers({ start: 3, end: 3 })).toBe("3");
		expect(lineNumbers({ start: 3, end: 8 })).toBe("3-8");
	});
});
