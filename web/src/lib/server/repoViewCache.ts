import { isDid } from "@atcute/lexicons/syntax";
import { didTag, handleTag, identifierTag, lookups } from "#lib/api/lookupCache.ts";
import { getRepoView, type RepoViewParams } from "#lib/api/repoView.ts";
import { didFromUri } from "#lib/api/uri.ts";
import type { Fetch } from "#lib/fetch.ts";

const TTL_MS = 5_000;

export const loadRepoView = (
	serviceUrl: string,
	fetch: Fetch,
	params: Omit<RepoViewParams, "viewer">,
	auth: { did: string } | null
): ReturnType<typeof getRepoView> => {
	const viewer = auth && isDid(auth.did) ? auth.did : undefined;
	const load = () => getRepoView(serviceUrl, fetch, { ...params, viewer });
	if (auth) return load();

	const { owner, name, canonicalOnly } = params;
	const key = JSON.stringify([
		serviceUrl,
		isDid(owner) ? owner : owner.toLowerCase(),
		name.toLowerCase(),
		canonicalOnly ?? false
	]);
	return lookups.lookup(
		`repo-view:${key}`,
		[identifierTag(owner)],
		load,
		(view) => {
			if ("redirect" in view || !view.complete || view.viewer) {
				return undefined;
			}
			return [
				didTag(view.owner.did),
				handleTag(view.owner.handle),
				didTag(didFromUri(view.repo.uri))
			];
		},
		TTL_MS
	);
};
