import { hasThemeImport, validateCSS } from "#lib/customTheme.ts";

const LEGACY_KEY = "tangled.theme.css";
const KEY = "tangled.theme.installed";
// the head script and the hydrated app share one sheet
const SHEET = Symbol.for(KEY);
type Theme = { css: string; allowExternal: boolean };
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
		return {
			css: validateCSS(theme.css, forEditor || theme.allowExternal),
			allowExternal: theme.allowExternal
		};
	} catch {
		return null;
	}
}

export function readInstalledTheme(): Theme | null {
	return readTheme(true);
}

export function restoreTheme(url = new URL(location.href)) {
	const theme = url.searchParams.get("notheme") === "1" ? null : readTheme(false);
	const doc = document as ThemedDocument;
	const installed = doc[SHEET];
	if (theme && installed?.css === theme.css && installed.allowExternal === theme.allowExternal) {
		if (
			installed.sheet instanceof HTMLStyleElement &&
			installed.sheet.matches(':has(~ style, ~ link[rel~="stylesheet" i])')
		)
			doc.head.append(installed.sheet);
		return;
	}
	if (installed) {
		if (installed.sheet instanceof CSSStyleSheet) {
			doc.adoptedStyleSheets = doc.adoptedStyleSheets.filter(
				(sheet) => sheet !== installed.sheet
			);
		} else installed.sheet.remove();
		delete doc[SHEET];
	}
	if (!theme?.css) return;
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
}

export function watchThemeStorage(onchange: () => void = restoreTheme) {
	const sync = (event: StorageEvent) => {
		if (event.key === KEY || event.key === LEGACY_KEY || event.key === null) onchange();
	};
	window.addEventListener("storage", sync);
	return () => window.removeEventListener("storage", sync);
}

export function saveTheme(css: string | null, allowExternal = false) {
	if (css !== null) {
		localStorage.setItem(
			KEY,
			JSON.stringify({ css: validateCSS(css, allowExternal), allowExternal })
		);
	}
	localStorage.removeItem(LEGACY_KEY);
	if (css === null) localStorage.removeItem(KEY);
	restoreTheme();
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
