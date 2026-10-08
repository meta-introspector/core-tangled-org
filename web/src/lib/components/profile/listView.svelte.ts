import { tick } from "svelte";

export type ListView = "cards" | "list";

export const listView = $state<{ current: ListView }>({ current: "cards" });

let active: ViewTransition | undefined;

export function showListView(next: ListView) {
	if (next === listView.current) return;
	if (!("startViewTransition" in document)) {
		listView.current = next;
		return;
	}
	active?.skipTransition();
	const root = document.documentElement;
	root.dataset.listSwitch = "";
	const transition = document.startViewTransition(async () => {
		listView.current = next;
		await tick();
	});
	active = transition;
	transition.finished.finally(() => {
		if (active !== transition) return;
		active = undefined;
		delete root.dataset.listSwitch;
	});
}
