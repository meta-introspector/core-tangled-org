// the lightbox opens images that are not inside a link, so each of those gets a
// button around it that the keyboard can reach. this runs on sanitised html: the
// allowlist has no buttons, so every button here is ours, its tags are well formed
// and no attribute value holds a raw ">"
const TAG = /<(\/?)(a|picture|img)\b[^>]*>/g;

export const ZOOM_IMAGE = "data-zoom-image";

const OPEN = `<button type="button" ${ZOOM_IMAGE} aria-label="View image" class="max-w-full cursor-zoom-in rounded-sm">`;
const CLOSE = "</button>";

export const wrapZoomableImages = (html: string): string => {
	let links = 0;
	// one entry per open <picture>: whether it went into a button
	const pictures: boolean[] = [];
	return html.replace(TAG, (tag, closing: string, name: string) => {
		if (name === "picture") {
			if (closing) return pictures.pop() ? tag + CLOSE : tag;
			const wrap = links === 0 && pictures.length === 0;
			pictures.push(wrap);
			return wrap ? OPEN + tag : tag;
		}
		if (name === "a") {
			links = Math.max(0, links + (closing ? -1 : 1));
			return tag;
		}
		return links > 0 || pictures.length > 0 ? tag : OPEN + tag + CLOSE;
	});
};
