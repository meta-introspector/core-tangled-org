import { PRESET_NAMES, presetMode, themeLabel, type Preset } from "#lib/theme.ts";
import fern from "#routes/settings/appearance/presets/fern.css?raw";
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
	{ label: "Letterpress", group: "Starters", value: "letterpress", css: letterpress },
	{ label: "Fern", group: "Starters", value: "fern", css: fern },
	...PRESET_NAMES.map(shippedStarter)
];

export { template };
