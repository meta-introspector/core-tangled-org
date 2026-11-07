import { browser } from "$app/env";

const KEY = "tangled:highlight-rev-ids";

let enabled = $state(!browser || localStorage.getItem(KEY) !== "false");

/** whether SHAs and change ids color their unique prefix, kept in this browser */
export const revIdHighlight = {
	get enabled() {
		return enabled;
	},
	set enabled(next: boolean) {
		enabled = next;
		try {
			localStorage.setItem(KEY, String(next));
		} catch {
			// private browsing can refuse storage, the toggle then lasts the visit
		}
	}
};
