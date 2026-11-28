import { expect, it } from "vitest";
import { hookRule, selectorAt, themeRules } from "#routes/settings/appearance/hookRule.ts";

const button = {
	selector: ".tngl-button",
	properties: ["--color-background-default", "--radius-md"]
};
const style = { getPropertyValue: (key: string) => (key === "--radius-md" ? "1em" : " #abc ") };

it("jumps to a bare selector in a top-level list, not a comment, string or nested rule", () => {
	const css = `/* 😀 .tngl-button {} */
		@media (width > 40rem) { .tngl-button { color: red; } }
		[data-example=".tngl-button"] { color: plum; }
		.tngl-button:hover, [title=".tngl-button { }"] { content: "}\\""; }
		:is(.a, .tngl-button, .b) { opacity: .5; }
		.tngl-card, /* grouped */ .tngl-button /*button*/ { color: blue }`;
	const rules = themeRules(css);
	expect(hookRule(css, rules, button, "dark", style)).toEqual({
		offset: css.lastIndexOf(".tngl-button"),
		append: ""
	});
	expect(selectorAt(rules, css.indexOf("plum"))).toBeUndefined();
	expect(selectorAt(rules, css.indexOf("red"))).toBe(".tngl-button");
	expect(selectorAt(rules, css.indexOf("blue"))).toBe(
		".tngl-card, /* grouped */ .tngl-button /*button*/"
	);
	expect(selectorAt(rules, css.indexOf("😀"))).toBeUndefined();
	expect(selectorAt(rules, css.indexOf("@media"))).toBeUndefined();
});

it("inserts a rule just for the active mode, preserving sampled values and line endings", () => {
	const css = `/* Tangled */\r\n\r\n.dark .tngl-button { color: red }  `;
	const { offset, append } = hookRule(css, themeRules(css), button, "light", style);
	expect(append).toBe(
		"\r\n\r\n:root:not(.dark) .tngl-button {\r\n\t--color-background-default: #abc;\r\n\t--radius-md: 1em;\r\n}\r\n"
	);
	expect((css + append).slice(offset)).toMatch(/^--color-background-default: #abc;/);
	expect(selectorAt(themeRules(css + append), offset)).toBe(":root:not(.dark) .tngl-button");
});

it("reopens each mode's own rule before a shared rule, without appending a duplicate", () => {
	const css = `.tngl-button {}\n.dark .tngl-button {}\n:root:not(.dark) .tngl-button {}`;
	const rules = themeRules(css);
	for (const [mode, selector] of [
		["light", ":root:not(.dark)"],
		["dark", ".dark"]
	] as const) {
		expect(hookRule(css, rules, button, mode, style)).toEqual({
			offset: css.indexOf(selector),
			append: ""
		});
	}
});

it("skips oversized drafts and ignores rule-shaped text in unfinished strings", () => {
	expect(themeRules(".tngl-card {}".repeat(3000))).toEqual([]);
	expect(themeRules(`"unfinished .tngl-card {}\\`)).toEqual([]);
});

it("starts and reuses a nested text rule with a pickable rendered color", () => {
	const target = { selector: ".tngl-markdown a", properties: ["color"] };
	const rendered = { getPropertyValue: () => "rgba(56, 33, 80, 0.8)" };
	const { append } = hookRule("", [], target, "light", rendered);
	expect(append).toBe(":root:not(.dark) .tngl-markdown a {\n\tcolor: #382150cc;\n}\n");
	expect(hookRule(append, themeRules(append), target, "light", rendered)).toEqual({
		offset: 0,
		append: ""
	});
});
