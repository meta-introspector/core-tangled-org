import { expect, it } from "vitest";
import { fromHex, toHex, rememberColor } from "#lib/components/editor/pickerColor.ts";

it("opens shorthand without losing hue on neutrals", () => {
	expect(fromHex("#aaa", 45)).toMatchObject({ hue: 45, saturation: 0 });
	expect(toHex(fromHex("#abc"))).toBe("#aabbcc");
});

it("round trips each hue sector without changing the alpha byte", () => {
	for (const hex of [
		"#ff8800",
		"#99fc17",
		"#459b7b",
		"#445566",
		"#a175c2",
		"#bb2571",
		"#000000",
		"#ffffff"
	]) {
		expect(toHex(fromHex(hex + "CC"))).toBe(hex + "CC");
	}
	expect(toHex({ ...fromHex("#ef0307CC"), hue: 120 })).toBe("#03ef03CC");
});

it("keeps eight colors newest-first, with distinct transparency but no equivalent duplicates", () => {
	const recent = [
		"#123456",
		"#aabbccff",
		"#aabbcc80",
		"#111111",
		"#222222",
		"#333333",
		"#444444",
		"#555555"
	];
	expect(rememberColor("#ABC", recent)).toEqual([
		"#aabbcc",
		"#123456",
		"#aabbcc80",
		"#111111",
		"#222222",
		"#333333",
		"#444444",
		"#555555"
	]);
	expect(rememberColor("#456", recent)).toEqual(["#445566", ...recent.slice(0, 7)]);
});
