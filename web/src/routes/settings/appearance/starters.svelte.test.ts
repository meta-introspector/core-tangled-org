import { expect, it, onTestFinished } from "vitest";
import appCSS from "/src/app.css?inline";
import { validateCSS } from "#lib/customTheme.ts";
import { PRESET_NAMES, presetMode, presetsFor } from "#lib/theme.ts";
import { starters } from "#routes/settings/appearance/starters.ts";

it.each(PRESET_NAMES)("reproduces %s over another base palette", (preset) => {
	const { css } = starters.find(({ value }) => value === preset)!;
	const frame = document.createElement("iframe");
	document.body.append(frame);
	onTestFinished(() => frame.remove());
	const doc = frame.contentDocument!;
	const root = doc.documentElement;
	const mode = presetMode(preset);
	root.dataset.theme = mode;
	root.classList.toggle("dark", mode === "dark");
	const attr = `data-palette-${mode}`;
	root.setAttribute(attr, preset);
	const site = doc.createElement("style");
	site.textContent = appCSS;
	doc.head.append(site);
	const style = frame.contentWindow!.getComputedStyle(root);
	const colors = [...style].filter((name) => name.startsWith("--color-"));
	const read = () => colors.map((name) => style.getPropertyValue(name));
	const expected = read();
	root.setAttribute(
		attr,
		presetsFor(mode).find((other) => other !== preset && other !== mode)!
	);
	expect(read()).not.toEqual(expected);
	const custom = doc.createElement("style");
	custom.textContent = validateCSS(css);
	doc.head.append(custom);
	expect(read()).toEqual(expected);
	root.classList.toggle("dark");
	root.dataset.theme = mode === "dark" ? "light" : "dark";
	const opposite = read();
	custom.remove();
	expect(read()).toEqual(opposite);
});
