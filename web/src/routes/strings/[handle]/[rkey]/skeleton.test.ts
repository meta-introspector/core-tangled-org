import { describe, expect, it } from "vitest";
import capture from "#lib/bones/strings-stringview--code-file.bones.json";

const isContainer = (bone: unknown[]) => bone[5] === true;
const area = (bone: unknown[]) => (bone[2] as number) * (bone[3] as number);
const codeLineHeight = 20;

describe("string page skeleton", () => {
	it.each(Object.entries(capture.breakpoints))("fills the page at %spx", (_, shot) => {
		const card = shot.bones.filter(isContainer).reduce((a, b) => (area(b) > area(a) ? b : a));
		expect([card[0], card[2]]).toEqual([0, 100]);
		expect(card[3]).toBeGreaterThanOrEqual(30 * codeLineHeight);
	});
});
