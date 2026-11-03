import type { SelectedLineRange } from "@pierre/diffs";
import { browser } from "$app/env";
import { diffLineAnchor, parseDiffLineAnchor } from "#lib/components/repo/lineAnchor.ts";

const PREFIX = "#file-";

const FRAGMENT_SAFE = /%(2F|3F|40|24|26|2B|2C|3B|3D)/g;

export const fileAnchor = (name: string, range?: SelectedLineRange | null): string =>
	PREFIX +
	encodeURIComponent(name).replace(FRAGMENT_SAFE, (_, hex: string) =>
		String.fromCharCode(parseInt(hex, 16))
	) +
	(range ? `:${diffLineAnchor(range)}` : "");

const fileFromAnchor = (
	hash: string
): { name: string; range: SelectedLineRange | null } | undefined => {
	if (!hash.startsWith(PREFIX)) return undefined;
	const body = hash.slice(PREFIX.length);
	const split = body.lastIndexOf(":");
	const range = split < 0 ? null : parseDiffLineAnchor(body.slice(split + 1));
	try {
		return { name: decodeURIComponent(range ? body.slice(0, split) : body), range };
	} catch {
		return undefined;
	}
};

const SETTLE_MS = 250;
const ATTEMPTS = 60;

const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Space", "Home", "End"]);

/**
 * Re-aligns deep-linked file anchor while streamed hunks settle layout heights.
 */
export const jumpToAnchoredFile = (
	jump: (name: string, range: SelectedLineRange | null) => number | undefined
): void => {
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
		const target = fileFromAnchor(hash);
		const anchor = hash;
		if (!target || anchor === landed) return;

		let attempts = 0;
		let previous: number | undefined;
		const give = () => {
			clearInterval(timer);
			window.removeEventListener("wheel", give);
			window.removeEventListener("keydown", onKey);
			window.removeEventListener("pointerdown", give);
		};
		const onKey = (event: KeyboardEvent) => {
			if (SCROLL_KEYS.has(event.key)) give();
		};
		const settle = () => {
			const at = jump(target.name, target.range);
			if (at != null && at === previous) landed = anchor;
			previous = at;
			if (landed === anchor || ++attempts > ATTEMPTS) give();
		};
		const timer = setInterval(settle, SETTLE_MS);
		settle();
		window.addEventListener("wheel", give, { passive: true });
		window.addEventListener("keydown", onKey);
		window.addEventListener("pointerdown", give);
		return give;
	});
};
