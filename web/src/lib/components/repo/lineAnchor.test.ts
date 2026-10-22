import { describe, expect, it } from "vitest";
import { lineAnchor, parseLineAnchor } from "#lib/components/repo/lineAnchor.ts";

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
