import type { ClientInit, HandleClientError } from "@sveltejs/kit/hooks";
import { httpErrorBody, isSpaceUpdating } from "#lib/api/load.ts";
import { restoreViewerCookie } from "#lib/auth/viewer.ts";

export const init: ClientInit = () => {
	restoreViewerCookie();
};

// kit catches streamed rejections as unknown client errors
export const handleError: HandleClientError = ({ kind, error }) => {
	if (kind !== "unknown") return;
	if (isSpaceUpdating(error)) return httpErrorBody(error);
	console.error(error);
};
