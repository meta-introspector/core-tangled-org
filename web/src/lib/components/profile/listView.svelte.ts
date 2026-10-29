import { flushSync, tick } from "svelte";

export type ListView = "cards" | "list";

export const listView = $state<{ current: ListView }>({ current: "cards" });

let active: ViewTransition | undefined;

function skipOffscreen(next: ListView): HTMLElement[] {
	const items = [...document.querySelectorAll<HTMLElement>(".list-morph > *")];
	const prev = listView.current;
	const root = document.documentElement;
	const scroll = root.scrollTop;
	const before = items.map((el) => el.getBoundingClientRect());
	flushSync(() => (listView.current = next));
	const after = items.map((el) => el.getBoundingClientRect());
	flushSync(() => (listView.current = prev));
	root.scrollTop = scroll;
	const height = window.innerHeight;
	items.forEach((el, i) => {
		const top = Math.min(before[i].top, after[i].top);
		const bottom = Math.max(before[i].bottom, after[i].bottom);
		el.toggleAttribute("data-vt-skip", top >= height || bottom <= 0);
	});
	return items;
}

export function showListView(next: ListView) {
	if (next === listView.current) return;
	if (!("startViewTransition" in document)) {
		listView.current = next;
		return;
	}
	active?.skipTransition();
	const root = document.documentElement;
	const items = skipOffscreen(next);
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
		for (const el of items) el.removeAttribute("data-vt-skip");
	});
}
