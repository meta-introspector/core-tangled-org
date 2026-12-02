import { isDid, isHandle } from "@atcute/lexicons/syntax";
import { error, redirect } from "@sveltejs/kit";
import { tryHostForKnot } from "#lib/api/_request.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { repoSyncing } from "#lib/api/repo.ts";
import { REPO_OVERVIEW } from "#lib/api/repoIndex.ts";
import { accessFor, NO_ACCESS } from "#lib/api/access.ts";
import { canonicalHandle, profileIdentifier } from "#lib/api/identity.ts";
import { early, settle, stream, toHttpError } from "#lib/api/load.ts";
import type { RepoViewData } from "#lib/api/repoView.ts";
import { didFromUri } from "#lib/api/uri.ts";
import type { KnotInfo, RepoHeaderInfo } from "#lib/components/repo/types.ts";
import { loadRepoView } from "#lib/server/repoViewCache.ts";
import { renderInline } from "#lib/markup/inline.ts";
import { markdownToText } from "#lib/markup/text.ts";
import type { LayoutServerLoad } from "./$types";

const toRepoInfo = ({ owner, repo, repoPds, public: isPublic }: RepoViewData): RepoHeaderInfo => {
	const { uri, value, knot, git } = repo;
	const { declaration, spindle, description, createdAt, website, topics, source } = value;
	return {
		uri,
		rkey: declaration.name.toLowerCase(),
		name: declaration.name,
		ownerDid: owner.did,
		ownerHandle: profileIdentifier(owner.handle, owner.did),
		repoDid: didFromUri(uri),
		knot: knot ?? "",
		pds: repoPds,
		spindle: tryHostForKnot(spindle),
		spindleNamed: spindle,
		// bobbin can lag the knot, so the record's own visibility counts too
		private: !isPublic && value.visibility !== "public",
		description,
		displayDescription: description
			? { html: renderInline(description), text: markdownToText(description.trim()) }
			: null,
		createdAt,
		website,
		topics,
		importSource: source && "uri" in source ? source.uri : undefined,
		git
	};
};

export const load: LayoutServerLoad = async (event) => {
	event.depends(REPO_OVERVIEW);
	const { auth, publicConfig } = await event.parent();
	const { handle: owner, repo: name } = event.params;
	if (!isDid(owner) && !isHandle(owner)) error(404, "Not found");

	const canonicalOnly = !event.isDataRequest || isDid(owner);
	const resolved = stream(
		(async () => {
			const result = await loadRepoView(
				publicConfig.bobbinUrl,
				event.fetch,
				{ owner, name, canonicalOnly },
				auth
			).catch((cause) => toHttpError(cause, "Could not load repository"));
			const canonical =
				"redirect" in result
					? result.redirect
					: canonicalOnly && canonicalHandle(result.owner.handle);
			if (
				canonical &&
				isHandle(canonical) &&
				owner.toLowerCase() !== canonical.toLowerCase()
			) {
				const suffix = event.url.pathname.split("/").slice(2).join("/");
				redirect(307, `/${canonical}/${suffix}${event.url.search}`);
			}
			if ("redirect" in result) error(404, "Not found");

			const { repoPds, source } = result;
			const viewerState = auth && isDid(auth.did) ? result.viewer : undefined;
			const knotInfo: KnotInfo = {
				needsUpgrade:
					publicConfig.fosterKnotUrl &&
					repoPds &&
					URL.parse(repoPds)?.host === publicConfig.fosterKnotUrl
						? "foster-knot"
						: null
			};
			return {
				repo: toRepoInfo(result),
				counts: result.counts,
				viewerStarRkey: viewerState?.starRkey ?? null,
				viewerSubscriptionRkey: viewerState?.subscriptionRkey ?? null,
				viewerAccess: viewerState ? accessFor(viewerState.role) : NO_ACCESS,
				source: source ?? null,
				knotInfo
			};
		})()
	);

	const ctx = createBobbinClient({ serviceUrl: publicConfig.bobbinUrl, fetch: event.fetch });
	const syncing = stream(resolved.then(({ repo }) => repoSyncing(ctx, repo, auth?.did)));
	if (canonicalOnly) return { ...(await resolved), syncing };

	await early(event, resolved);
	const field = <K extends keyof Awaited<typeof resolved>>(name: K) =>
		stream(resolved.then((view) => view[name]));
	return settle(
		{
			repo: field("repo"),
			counts: field("counts"),
			viewerStarRkey: field("viewerStarRkey"),
			viewerSubscriptionRkey: field("viewerSubscriptionRkey"),
			viewerAccess: field("viewerAccess"),
			source: field("source"),
			knotInfo: field("knotInfo"),
			syncing
		},
		event
	);
};
