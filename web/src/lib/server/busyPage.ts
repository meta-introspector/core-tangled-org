import { readFileSync } from "node:fs";

// the build prerenders routes/_internal/busy into prerendered/, a sibling of server/. its
// entries/ and chunks/ both sit one level down, so this finds it from either. dev and
// tests have no build, so they answer a shed in plain text
const BUILT = new URL("../../prerendered/_internal/busy.html", import.meta.url);

const read = (file: URL) => {
	try {
		return readFileSync(file, "utf8");
	} catch {
		return undefined;
	}
};

export const busyHtml = read(BUILT);
