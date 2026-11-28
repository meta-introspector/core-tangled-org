import { expect, it, onTestFinished } from "vitest";
import { resolveColors } from "#routes/settings/appearance/resolveColors.ts";

function preview() {
	const frame = document.createElement("iframe");
	frame.sandbox.add("allow-same-origin");
	document.body.append(frame);
	onTestFinished(() => frame.remove());
	return frame.contentDocument!;
}

it("samples the matching element in the preview’s current mode", () => {
	const doc = preview();
	const sheet = doc.createElement("style");
	sheet.textContent = `:root { --ink: red; color-scheme: light; }
		:root.dark { --ink: blue; color-scheme: dark; }
		@property --edge { syntax: '<color>'; inherits: false; initial-value: white; }
		.card { --ink: lime; --edge: purple; color: #123456; }
		.muted { --ink: initial; }`;
	doc.head.append(sheet);
	doc.body.innerHTML = '<section class="card"><p></p></section><p class="muted"></p>';
	const sources = [
		{ source: "var(--ink)", selector: ":root" },
		{ source: "var(--ink)", selector: ".card p" },
		{ source: "var(--edge)", selector: ".card" },
		{ source: "currentColor", selector: ".card" },
		{ source: "var(--ink, coral)", selector: ".muted" },
		{ source: "light-dark(white, black)", selector: ".card" },
		{ source: "var(--ink)", selector: ".card p" }
	].map((item, offset) => ({ ...item, offset }));
	function sample() {
		const before = doc.documentElement.outerHTML;
		const colors = resolveColors(doc, sources);
		expect(doc.documentElement.outerHTML).toBe(before);
		expect(colors.map(({ offset, source }) => [offset, source])).toEqual(
			sources.map(({ offset, source }) => [offset, source])
		);
		return colors.map(({ hex }) => hex);
	}
	expect(sample()).toEqual([
		"#ff0000",
		"#00ff00",
		"#800080",
		"#123456",
		"#ff7f50",
		"#ffffff",
		"#00ff00"
	]);
	doc.documentElement.classList.add("dark");
	expect(sample()).toEqual([
		"#0000ff",
		"#00ff00",
		"#800080",
		"#123456",
		"#ff7f50",
		"#000000",
		"#00ff00"
	]);
});

it("converts modern and legacy colors without premultiplying translucent channels", () => {
	const doc = preview();
	const inputs = [
		"#AbC",
		"rgb(31, 63, 127)",
		"rgba(31, 63, 127, 0)",
		"rgb(31 63 127 / 1%)",
		"hsl(240 100% 50%)",
		"oklch(50% 0 0)",
		"color-mix(in srgb, red, blue)",
		"transparent"
	];
	const colors = resolveColors(
		doc,
		inputs.map((source, offset) => ({ offset, source }))
	);
	expect(colors.map(({ hex }) => hex)).toEqual([
		"#AbC",
		"#1f3f7f",
		"#1f3f7f00",
		"#1f3f7f03",
		"#0000ff",
		"#636363",
		"#800080",
		"#00000000"
	]);
});

it("skips unresolved, non-color and CSS-wide values instead of sampling black", () => {
	const doc = preview();
	doc.body.style.cssText = "--a: var(--b); --b: var(--a); --size: 1em; --empty: ;";
	const colors = resolveColors(doc, [
		...[
			"var(--missing)",
			"var(--a)",
			"var(--size, red)",
			"solid",
			"initial",
			"revert",
			"inherit",
			"var(--missing, unset)",
			"var(--a, var(--b, black))",
			"var(--empty, red)"
		].map((source, offset) => ({ offset, source, selector: "body" })),
		{ offset: 50, selector: "[", source: "var(--size, red)" },
		{ offset: 60, selector: ".absent", source: "var(--missing, red)" },
		{ offset: 70, selector: ".absent", source: "#abc" }
	]);
	expect(colors).toEqual([
		{ offset: 8, source: "var(--a, var(--b, black))", hex: "#000000" },
		{ offset: 70, source: "#abc", hex: "#abc" }
	]);
});

it("keeps literal colors in inactive rules, without inventing a scope", () => {
	const doc = preview();
	const sources = [
		"rgb(1 2 3)",
		"blue",
		"hsl(.5turn 100% 50%)",
		"currentColor",
		"ButtonText",
		"rgb(from Canvas r g b)",
		"light-dark(red, green)",
		"var(--ink, red)"
	].map((source, offset) => ({ offset, source, selector: ".dark" }));
	expect(resolveColors(doc, sources).map(({ hex }) => hex)).toEqual([
		"#010203",
		"#0000ff",
		"#00ffff"
	]);
});
