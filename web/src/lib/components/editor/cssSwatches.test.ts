import { expect, it } from "vitest";
import { colorSources, cssSwatches } from "#lib/components/editor/cssSwatches.ts";

it("finds hex values, not ID selectors, quoted text or comments", () => {
	const css = `#abc:hover, [title="#bbbbbb"] {
/* 😀 : #123; */ background: linear-gradient(#ABC, #abcdef80);
 content: 'hello; color:#bad'; border: 1px solid #C0FFEE;
 --alpha: #bCd4; invalid: #abcd123 #abcdefz; }`;
	expect(cssSwatches(css)).toEqual(
		["#ABC", "#abcdef80", "#C0FFEE", "#bCd4"].map((source) => ({
			hex: source === "#bCd4" ? "#bbCCdd44" : source,
			source,
			offset: css.indexOf(source)
		}))
	);
});

it("keeps the whole expression and its enclosing selector", () => {
	const palette = "light-dark(var(--base, #abc), rgb(0 0 0 / 80%))";
	const mix = "color-mix(in oklab, var(--ink), /* ) */ white)";
	const scoped = '.dark [data-kind="{x}"]';
	const css = `/* 😀 */ :root { --base: ${palette}; }
		@media (width > 0px) { ${scoped} { background: linear-gradient(${mix}, red 90%);
			box-shadow: 0 0 1px #0004, 2px 2px var(--shadow); } }
		.dark { color: rebeccapurple }`;
	const entries = [
		[palette, ":root"],
		[mix, scoped],
		["red", scoped],
		["#0004", scoped],
		["var(--shadow)", scoped],
		["rebeccapurple", ".dark"]
	];
	expect(colorSources(css)).toEqual(
		entries.map(([source, selector]) => ({ source, selector, offset: css.indexOf(source) }))
	);
	expect(cssSwatches(css).map(({ source }) => source)).toEqual(["#0004"]);
});

it("recognizes modern color functions without splitting their parameters", () => {
	const expressions = [
		"RGB(1 2 3)",
		"rgba(0, 0, 0, .1)",
		"hsl(1 2% 3%)",
		"hsla(1, 2%, 3%, 1)",
		"hwb(1 2% 3%)",
		"lab(50% -1 20)",
		"lch(10% 1 10)",
		"oklab(0.5 0.1 0.2)",
		"oklch(0.5 0.1 20)",
		"color(display-p3 1 0 1)"
	];
	const css = `.x { background: conic-gradient(${expressions.join(", ")}) }`;
	expect(colorSources(css).map(({ source }) => source)).toEqual(expressions);
});

it("skips escaped tokens, resources, CSS-wide keywords and unrelated identifiers", () => {
	const css = String.raw`a { background: url(foo;#abc) \#123, "red", r\ed, \31 red;
		font: blue; color: inherit !important; animation-name: green;
		filter: drop-shadow(0 0 1px PapayaWhip); }`;
	expect(colorSources(css).map(({ source }) => source)).toEqual(["PapayaWhip"]);
});

it("distinguishes a shorthand color from the same identifier used as a name", () => {
	const css = "a { caret: block red; animation-name: red; }";
	expect(colorSources(css)).toEqual([
		{ source: "red", offset: css.indexOf("red"), selector: "a" }
	]);
});

it("keeps sibling colors in declarations containing variables", () => {
	const css = `a { background: linear-gradient(to top, var(--ink), light-dark(white, black), blue);
		scrollbar-color: var(--thumb) silver; }`;
	expect(colorSources(css).map(({ source }) => source)).toEqual([
		"var(--ink)",
		"light-dark(white, black)",
		"blue",
		"var(--thumb)",
		"silver"
	]);
});

it("keeps completed declarations but not an unfinished color function", () => {
	const css = "a { color: #abc; background: rgb(1 2 3";
	expect(colorSources(css).map(({ source }) => source)).toEqual(["#abc"]);
});

it("skips oversized stylesheets and deeply nested fallback chains", () => {
	expect(colorSources("a { color:#abc; }".repeat(3000))).toEqual([]);
	const deep = "var(--x,".repeat(2000) + "red" + ")".repeat(2000);
	expect(colorSources(`a { color: ${deep}; }`)).toHaveLength(0);
});

it("skips unfinished strings, comments and nested functions", () => {
	expect(colorSources("a { content:'unfinished; color:#abc; ")).toEqual([]);
	expect(colorSources("a { /* unfinished; color:#abc; ")).toEqual([]);
	expect(colorSources("a { color: var(" + "(".repeat(3000) + "#abc")).toEqual([]);
});
