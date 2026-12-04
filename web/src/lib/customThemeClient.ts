import { hasThemeImport, validateCSS } from "#lib/customTheme.ts";
import {
	DEFAULT_THEME,
	presetMode,
	readTheme as readBuiltInTheme,
	setThemeAttributes
} from "#lib/theme.ts";

const LEGACY_KEY = "tangled.theme.css";
const KEY = "tangled.theme.installed";
// the head script and the hydrated app share one sheet
const SHEET = Symbol.for(KEY);
type Mode = "light" | "dark" | "system";
type Theme = { css: string; allowExternal: boolean; disabled?: true; mode?: Mode };
type ThemedDocument = Document & { [SHEET]?: Theme & { sheet: CSSStyleSheet | HTMLStyleElement } };

function readTheme(forEditor: boolean): Theme | null {
	try {
		const record = localStorage.getItem(KEY);
		if (record === null) {
			const legacy = localStorage.getItem(LEGACY_KEY);
			return legacy === null ? null : { css: validateCSS(legacy), allowExternal: false };
		}
		const theme = JSON.parse(record);
		if (typeof theme?.css !== "string" || typeof theme.allowExternal !== "boolean") return null;
		const mode = theme.mode;
		return {
			css: validateCSS(theme.css, forEditor || theme.allowExternal),
			allowExternal: theme.allowExternal,
			...(theme.disabled === true && { disabled: true }),
			...((mode === "light" || mode === "dark" || mode === "system") && { mode })
		};
	} catch {
		return null;
	}
}

export function readInstalledTheme(): Theme | null {
	return readTheme(true);
}

export function restoreTheme(url = new URL(location.href)) {
	const saved = url.searchParams.get("notheme") === "1" ? null : readTheme(false);
	const theme = saved?.css && !saved.disabled ? saved : null;
	const doc = document as ThemedDocument;
	const installed = doc[SHEET];
	if (theme || installed) {
		const base = readBuiltInTheme();
		// Older custom themes used the built-in light/dark preference.
		const mode = theme?.mode ?? (base.system ? "system" : presetMode(base.preset));
		const appearance =
			mode === "system" ? DEFAULT_THEME : ({ system: false, preset: mode } as const);
		if (setThemeAttributes(theme ? appearance : base)) {
			window.dispatchEvent(new Event("themechange"));
		}
	}
	if (theme && installed?.css === theme.css && installed.allowExternal === theme.allowExternal) {
		if (
			installed.sheet instanceof HTMLStyleElement &&
			installed.sheet.matches(':has(~ style, ~ link[rel~="stylesheet" i])')
		)
			doc.head.append(installed.sheet);
		return true;
	}
	if (installed) {
		if (installed.sheet instanceof CSSStyleSheet) {
			doc.adoptedStyleSheets = doc.adoptedStyleSheets.filter(
				(sheet) => sheet !== installed.sheet
			);
		} else installed.sheet.remove();
		delete doc[SHEET];
	}
	if (!theme) return false;
	if (theme.allowExternal && theme.css.includes("@") && hasThemeImport(theme.css)) {
		// replaceSync ignores @import
		const sheet = doc.createElement("style");
		sheet.textContent = theme.css;
		doc.head.append(sheet);
		doc[SHEET] = { ...theme, sheet };
	} else {
		// adopted sheets come after route styles, even ones loaded later
		const sheet = new CSSStyleSheet();
		sheet.replaceSync(theme.css);
		doc.adoptedStyleSheets.push(sheet);
		doc[SHEET] = { ...theme, sheet };
	}
	return true;
}

export function watchThemeStorage(onchange: () => void = restoreTheme) {
	const sync = (event: StorageEvent) => {
		if (event.key === KEY || event.key === LEGACY_KEY || event.key === null) onchange();
	};
	window.addEventListener("storage", sync);
	return () => window.removeEventListener("storage", sync);
}

export function saveTheme(css: string | null, allowExternal = false, mode?: Mode) {
	if (css !== null) {
		localStorage.setItem(
			KEY,
			JSON.stringify({ css: validateCSS(css, allowExternal), allowExternal, mode })
		);
	}
	localStorage.removeItem(LEGACY_KEY);
	if (css === null) localStorage.removeItem(KEY);
	restoreTheme();
}

export function setCustomThemeEnabled(enabled: boolean) {
	const theme = readInstalledTheme();
	if (!theme?.css) throw new Error("Apply a theme in the editor first.");
	if (enabled) validateCSS(theme.css, theme.allowExternal);
	localStorage.setItem(KEY, JSON.stringify({ ...theme, disabled: enabled ? undefined : true }));
	localStorage.removeItem(LEGACY_KEY);
	return restoreTheme();
}

export function restoreRemovedTheme(theme: Theme) {
	if (localStorage.getItem(KEY) !== null || localStorage.getItem(LEGACY_KEY) !== null)
		return false;
	// A theme with revoked external resources can remain saved while its CSS is inactive.
	localStorage.setItem(KEY, JSON.stringify({ ...theme, css: validateCSS(theme.css, true) }));
	restoreTheme();
	return true;
}

export function revokeThemeResources(expectedCSS: string) {
	const theme = readInstalledTheme();
	if (theme?.allowExternal && theme.css === expectedCSS) {
		localStorage.setItem(KEY, JSON.stringify({ ...theme, allowExternal: false }));
		restoreTheme();
	}
}
