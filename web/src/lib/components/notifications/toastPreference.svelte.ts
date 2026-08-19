import { browser } from "$app/environment";

// toasts are a property of this browser, not of the account, so the choice stays
// in local storage rather than in the notification preferences the appview holds.
const KEY = "tangled.notificationToasts";

let enabled = $state(true);

if (browser) enabled = window.localStorage.getItem(KEY) !== "off";

export const notificationToasts = {
	get enabled(): boolean {
		return enabled;
	},
	set enabled(value: boolean) {
		enabled = value;
		if (browser) window.localStorage.setItem(KEY, value ? "on" : "off");
	}
};
