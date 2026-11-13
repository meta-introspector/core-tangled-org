const revealMs = 200;
const siblingsAtMount = new WeakMap<Element, Set<Element>>();
const revealed = new WeakSet<Element>();

export function trackSkeleton(node: HTMLElement) {
	siblingsAtMount.set(node, new Set(node.parentElement?.children ?? []));
}

function containingOrigin(piece: HTMLElement) {
	for (let el = piece.parentElement; el; el = el.parentElement) {
		if (getComputedStyle(el).position === "static") continue;
		const rect = el.getBoundingClientRect();
		return {
			left: rect.left + el.clientLeft - el.scrollLeft,
			top: rect.top + el.clientTop - el.scrollTop
		};
	}
	return { left: -scrollX, top: -scrollY };
}

function pin(piece: HTMLElement) {
	const rect = piece.getBoundingClientRect();
	const origin = containingOrigin(piece);
	return () =>
		Object.assign(piece.style, {
			position: "absolute",
			left: `${rect.left - origin.left}px`,
			top: `${rect.top - origin.top}px`,
			width: `${rect.width}px`,
			height: `${rect.height}px`,
			margin: "0",
			pointerEvents: "none"
		});
}

export function skeletonExit(node: HTMLElement) {
	return () => {
		const seen = siblingsAtMount.get(node);
		const content = [...(node.parentElement?.children ?? [])].filter(
			(el) => !seen?.has(el) && !revealed.has(el) && !el.hasAttribute("data-skeleton")
		);
		if (content.length === 0 || matchMedia("(prefers-reduced-motion: reduce)").matches) {
			return { duration: 0 };
		}
		const pieces =
			getComputedStyle(node).display === "contents"
				? [...node.children].filter((el) => el instanceof HTMLElement)
				: [node];
		for (const apply of pieces.map(pin)) apply();
		for (const piece of pieces) {
			piece.animate([{ opacity: 1 }, { opacity: 0 }], {
				duration: revealMs,
				easing: "ease",
				fill: "forwards"
			});
		}
		for (const el of content) revealed.add(el);
		return { duration: revealMs };
	};
}
