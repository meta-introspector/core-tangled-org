import { browser } from "$app/env";

const KEYS = {
	treeOpen: "tangled:diff-tree-open",
	wrap: "tangled:diff-wrap"
};

type DiffPref = keyof typeof KEYS;

/** the file tree and line wrap last chosen in this browser, undefined until there is one */
export const readDiffPref = (pref: DiffPref): boolean | undefined => {
	if (!browser) return undefined;
	try {
		const value = localStorage.getItem(KEYS[pref]);
		return value === null ? undefined : value === "true";
	} catch {
		return undefined;
	}
};

export const writeDiffPref = (pref: DiffPref, value: boolean): void => {
	try {
		localStorage.setItem(KEYS[pref], String(value));
	} catch {
		// private browsing can refuse storage, the choice then lasts the visit
	}
};
