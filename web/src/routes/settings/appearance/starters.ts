import { generate, type CssNode } from "@eslint/css-tree";
import { PRESET_NAMES, presetMode, themeLabel, type Preset } from "#lib/theme.ts";
import cafe from "#routes/settings/appearance/presets/cafe.css?raw";
import estuary from "#routes/settings/appearance/presets/estuary.css?raw";
import fern from "#routes/settings/appearance/presets/fern.css?raw";
import iris from "#routes/settings/appearance/presets/iris.css?raw";
import letterpress from "#routes/settings/appearance/presets/letterpress.css?raw";
import template from "#routes/settings/appearance/presets/template.css?raw";

const sources = import.meta.glob<string>("/src/lib/palettes/*.css", {
	eager: true,
	query: "?raw",
	import: "default"
});

function declarations(preset: Preset) {
	const css = sources[`/src/lib/palettes/${preset}.css`].replace(/\/\*[\s\S]*?\*\//g, "");
	return Object.fromEntries(
		Array.from(css.matchAll(/(--[\w-]+):\s*([^;]+);/g), ([, name, value]) => [name, value])
	);
}

const palettes = Object.fromEntries(PRESET_NAMES.map((preset) => [preset, declarations(preset)]));

function shippedStarter(preset: Preset) {
	const mode = presetMode(preset);
	const label = themeLabel(preset);
	const tokens = { ...palettes.light, ...palettes[mode], ...palettes[preset] };
	const body = Object.entries(tokens)
		.map(([name, value]) => `\t${name}: ${value};`)
		.join("\n");
	const selector = mode === "dark" ? ":root.dark" : ":root:not(.dark)";
	return {
		label,
		group: "Site themes",
		value: preset,
		mode,
		css: `/* ${label} */\n${selector} {\n${body}\n}\n`
	};
}

export const starters = [
	{ label: "Template", group: "Starters", value: "template", css: template },
	{ label: "Cafe", group: "Starters", value: "cafe", css: cafe },
	{ label: "Letterpress", group: "Starters", value: "letterpress", css: letterpress },
	{ label: "Fern", group: "Starters", value: "fern", css: fern },
	{ label: "Estuary", group: "Starters", value: "estuary", css: estuary },
	{ label: "Iris", group: "Starters", value: "iris", css: iris },
	...PRESET_NAMES.map(shippedStarter)
];

// Only report a single appearance when every selector is scoped to it.
export function draftAppearance(sheet: CssNode | null) {
	if (sheet?.type !== "StyleSheet") return;
	let appearance: "light" | "dark" | undefined;
	const scoped = (selector: string, root: string) =>
		selector === root || selector.startsWith(root + " ") || selector.startsWith(root + ">");
	for (const rule of sheet.children) {
		if (rule.type !== "Rule" || rule.prelude.type !== "SelectorList") return;
		for (const branch of rule.prelude.children) {
			const selector = generate(branch);
			const mode =
				scoped(selector, ":root.dark") || scoped(selector, ".dark")
					? "dark"
					: scoped(selector, ":root:not(.dark)")
						? "light"
						: undefined;
			if (!mode || (appearance && appearance !== mode)) return;
			appearance = mode;
		}
	}
	return appearance;
}

export { template };
