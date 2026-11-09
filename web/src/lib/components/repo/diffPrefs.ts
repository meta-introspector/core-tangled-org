import { browser } from "$app/env";

// cookies, not localStorage, so the server renders the diff in its saved state
// and the first paint never flips, the same way the theme does
const COOKIES = {
	treeOpen: "diff-tree-open",
	wrap: "diff-wrap"
};
const YEAR = 60 * 60 * 24 * 365;

type DiffPref = keyof typeof COOKIES;

/** the file tree and line wrap last chosen in this browser, absent until there is one */
export type DiffPrefs = Partial<Record<DiffPref, boolean>>;

export const diffPrefsFrom = (get: (name: string) => string | undefined): DiffPrefs => {
	const prefs: DiffPrefs = {};
	for (const [pref, name] of Object.entries(COOKIES) as [DiffPref, string][]) {
		const value = get(name);
		if (value !== undefined) prefs[pref] = value === "true";
	}
	return prefs;
};

/** the browser's cookie stays current across client navigations, where the root
    layout's server read does not rerun */
export const readDiffPrefs = (fromServer: DiffPrefs | undefined): DiffPrefs => {
	if (!browser) return fromServer ?? {};
	const cookies = new Map(
		document.cookie.split(";").map((part) => {
			const [name, value] = part.trim().split("=");
			return [name, value];
		})
	);
	return diffPrefsFrom((name) => cookies.get(name));
};

export const writeDiffPref = (pref: DiffPref, value: boolean): void => {
	document.cookie = `${COOKIES[pref]}=${value}; path=/; max-age=${YEAR}; samesite=lax`;
};
