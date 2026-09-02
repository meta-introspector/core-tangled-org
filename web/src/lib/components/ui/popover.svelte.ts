export function popoverSingleton() {
	let openHide: (() => void) | undefined;

	return {
		claim(hide: () => void) {
			if (openHide && openHide !== hide) openHide();
			openHide = hide;
		},
		release(hide: () => void) {
			if (openHide === hide) openHide = undefined;
		}
	};
}

export function popoverAnchorName(prefix: string, id: string) {
	return `--${prefix}-${id.replace(/[^a-zA-Z0-9_-]/g, "-")}`;
}
