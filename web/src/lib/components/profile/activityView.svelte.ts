import { browser } from "$app/env";

export type ActivityView = "chart" | "punchcard";

const KEY = "tangled.activityView";

export const activityView = $state<{ current: ActivityView; animated: boolean }>({
	current: "chart",
	animated: false
});

export const restoreActivityView = (): void => {
	if (!browser) return;
	try {
		activityView.animated = false;
		activityView.current = localStorage.getItem(KEY) === "punchcard" ? "punchcard" : "chart";
	} catch {
		activityView.current = "chart";
	}
};

export const chooseActivityView = (view: ActivityView): void => {
	activityView.animated = true;
	activityView.current = view;
	try {
		if (view === "chart") localStorage.removeItem(KEY);
		else localStorage.setItem(KEY, view);
	} catch {
		return;
	}
};
