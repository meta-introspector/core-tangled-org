import { beforeEach, expect, it, onTestFinished } from "vitest";
import {
	readInstalledTheme,
	restoreTheme,
	revokeThemeResources,
	saveTheme,
	setCustomThemeEnabled,
	watchThemeStorage
} from "#lib/customThemeClient.ts";
import { applyTheme, readTheme } from "#lib/theme.ts";

const legacy = "tangled.theme.css";
const key = "tangled.theme.installed";

beforeEach(() => {
	const previous = [legacy, key].map((name) => [name, localStorage.getItem(name)] as const);
	saveTheme(null);
	onTestFinished(() => {
		for (const [name, value] of previous) {
			if (value === null) localStorage.removeItem(name);
			else localStorage.setItem(name, value);
		}
		restoreTheme();
	});
});

it.each([false, true])(
	"keeps CSS ahead of later route styles with permission %s",
	(allowExternal) => {
		const probe = document.body.appendChild(document.createElement("div"));
		probe.id = "theme-probe";
		const base = document.createElement("style");
		onTestFinished(() => {
			probe.remove();
			base.remove();
		});
		const color = () => getComputedStyle(probe).color;
		saveTheme("#theme-probe { color: green }", allowExternal);
		base.textContent = "#theme-probe { color: black }";
		document.head.append(base);
		expect(color()).toBe("rgb(0, 128, 0)");
		restoreTheme(new URL("/?notheme=1", location.origin));
		expect(color()).toBe("rgb(0, 0, 0)");
	}
);

it("migrates legacy CSS without inheriting permission, even for an identical replacement", () => {
	const css = "body { color: green }";
	localStorage.setItem(legacy, css);
	expect(readInstalledTheme()).toEqual({ css, allowExternal: false });
	saveTheme(css, true);
	expect(localStorage.getItem(legacy)).toBeNull();
	expect(readInstalledTheme()).toEqual({ css, allowExternal: true });
	saveTheme(css);
	expect(readInstalledTheme()).toEqual({ css, allowExternal: false });
	saveTheme(null);
	expect(readInstalledTheme()).toBeNull();
});

it("switches between a saved custom theme and the previous built-in theme", () => {
	const previous = readTheme();
	onTestFinished(() => {
		saveTheme(null);
		applyTheme(previous);
	});
	const root = document.documentElement;
	const css = ":root { --custom-theme-test: green }";
	const value = () => getComputedStyle(root).getPropertyValue("--custom-theme-test").trim();
	const builtIn = { system: false, preset: "snow" } as const;
	applyTheme(builtIn);
	saveTheme(css, false, "dark");
	expect(root.dataset.theme).toBe("dark");
	expect(root.dataset.paletteLight).toBeUndefined();
	expect(value()).toBe("green");

	setCustomThemeEnabled(false);
	restoreTheme();
	expect(readInstalledTheme()).toEqual({
		css,
		allowExternal: false,
		disabled: true,
		mode: "dark"
	});
	expect(root.dataset.theme).toBe("light");
	expect(root.dataset.paletteLight).toBe("snow");
	expect(value()).toBe("");
	expect(readTheme()).toEqual(builtIn);

	setCustomThemeEnabled(true);
	expect(root.dataset.theme).toBe("dark");
	expect(value()).toBe("green");
});

it("keeps an actual import rule until revocation without discarding the CSS", () => {
	const css = '@import url("https://127.0.0.1:1/theme.css");';
	const style = () =>
		Array.from(document.head.querySelectorAll("style")).find(
			(node) => node.textContent === css
		);
	saveTheme(css, true);
	const node = style();
	expect(node?.sheet?.cssRules[0]).toBeInstanceOf(CSSImportRule);
	restoreTheme();
	expect(style()).toBe(node);
	revokeThemeResources("unrelated");
	expect(style()).toBe(node);
	revokeThemeResources(css);
	expect(style()).toBeUndefined();
	expect(readInstalledTheme()).toEqual({ css, allowExternal: false });
	restoreTheme();
	expect(style()).toBeUndefined();
});

it("restores import sheet precedence only when route styles follow it", async () => {
	const css = '@import "https://127.0.0.1:1/theme.css" print; :root { --route-color: green }';
	const base = document.createElement("style");
	const meta = document.createElement("meta");
	onTestFinished(() => {
		base.remove();
		meta.remove();
	});
	const value = () =>
		getComputedStyle(document.documentElement).getPropertyValue("--route-color").trim();
	saveTheme(css, true);
	base.textContent = ":root { --route-color: black }";
	document.head.append(base);
	expect(value()).toBe("black");
	restoreTheme();
	await expect.poll(value).toBe("green");
	document.head.append(meta);
	restoreTheme();
	expect(document.head.lastElementChild).toBe(meta);
});

it("re-reads the stored grant when another tab revokes it or clears storage", () => {
	const css = ':root { --storage-test: url("https://example.com/sample.png") }';
	const value = () =>
		getComputedStyle(document.documentElement).getPropertyValue("--storage-test").trim();
	onTestFinished(watchThemeStorage());
	saveTheme(css, true);
	expect(value()).not.toBe("");
	localStorage.setItem(key, JSON.stringify({ css, allowExternal: false }));
	window.dispatchEvent(new StorageEvent("storage", { key }));
	expect(value()).toBe("");
	saveTheme(css, true);
	localStorage.removeItem(key);
	window.dispatchEvent(new StorageEvent("storage"));
	expect(value()).toBe("");
});
