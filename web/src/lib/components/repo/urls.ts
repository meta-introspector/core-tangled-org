import { routePath } from "$lib/routes";

// a rest param arrives decoded, so this code encodes each segment again. without that
// step a `#`, a `?` or a `%` in the path corrupts the url
export const encodePathSegments = (path: string): string =>
	path.split("/").map(encodeURIComponent).join("/");

export const baseName = (path: string): string => path.split("/").pop() ?? path;

export const rawBlobHref = (ownerHandle: string, repoName: string, ref: string, path: string) =>
	routePath(
		`/${ownerHandle}/${repoName}/raw/${encodeURIComponent(ref)}/${encodePathSegments(path)}`
	);
