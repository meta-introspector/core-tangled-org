import { page } from "$app/state";
import type { Attachment } from "svelte/attachments";

const PREFIX = "#comment-";

export const anchoredComment = (): string | undefined =>
	page.url.hash.startsWith(PREFIX) ? page.url.hash.slice(PREFIX.length) : undefined;

const settled = (node: Element) => {
	const running: Animation[] = [];
	for (let el: Element | null = node; el; el = el.parentElement)
		running.push(...el.getAnimations());
	return Promise.allSettled(running.map((animation) => animation.finished));
};

let landed: typeof page.url | undefined;

export const scrollToAnchor =
	(id: string | undefined): Attachment<HTMLElement> =>
	(node) => {
		const url = page.url;
		if (!id || url === landed || url.hash !== `#${id}`) return;
		landed = url;
		requestAnimationFrame(async () => {
			await settled(node);
			if (node.isConnected) node.scrollIntoView({ block: "start" });
		});
	};
