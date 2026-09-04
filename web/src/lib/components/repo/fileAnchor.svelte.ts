import { browser } from "$app/environment";

const PREFIX = "#file-";

export const fileAnchor = (name: string): string => PREFIX + encodeURIComponent(name);

const fileFromAnchor = (hash: string): string | undefined =>
	hash.startsWith(PREFIX) ? decodeURIComponent(hash.slice(PREFIX.length)) : undefined;

const SETTLE_MS = 250;
const ATTEMPTS = 60;

const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Space", "Home", "End"]);

/**
 * Re-aligns deep-linked file anchor while streamed hunks settle layout heights.
 */
export const jumpToAnchoredFile = (jump: (name: string) => number | undefined): void => {
	let hash = $state(browser ? location.hash : "");
	let landed: string | undefined;

	$effect(() => {
		const track = () => {
			hash = location.hash;
			landed = undefined;
		};
		window.addEventListener("hashchange", track);
		return () => window.removeEventListener("hashchange", track);
	});

	$effect(() => {
		const name = fileFromAnchor(hash);
		if (!name || name === landed) return;

		let attempts = 0;
		let previous: number | undefined;
		const give = () => {
			clearInterval(timer);
			window.removeEventListener("wheel", give);
			window.removeEventListener("keydown", onKey);
		};
		const onKey = (event: KeyboardEvent) => {
			if (SCROLL_KEYS.has(event.key)) give();
		};
		const settle = () => {
			const at = jump(name);
			if (at != null && at === previous) landed = name;
			previous = at;
			if (landed === name || ++attempts > ATTEMPTS) give();
		};
		const timer = setInterval(settle, SETTLE_MS);
		settle();
		window.addEventListener("wheel", give, { passive: true });
		window.addEventListener("keydown", onKey);
		return give;
	});
};
