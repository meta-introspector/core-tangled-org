import type { ClientInit } from "@sveltejs/kit/hooks";
import { restoreViewerCookie } from "#lib/auth/viewer.ts";

export const init: ClientInit = () => {
	restoreViewerCookie();
};
