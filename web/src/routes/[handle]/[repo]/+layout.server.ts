import { isDid, isHandle } from "@atcute/lexicons/syntax";
import { error, redirect } from "@sveltejs/kit";
import { NO_ACCESS, resolveRepoAccess } from "$lib/api/access";
import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { gitTarget, resolveDefaultBranch } from "$lib/api/gitclient";
import { getStarRkey, getSubscriptionRkey } from "$lib/api/graph";
import { resolveMiniDoc } from "$lib/api/identity";
import { early, hold, orNull, parallel, settle, stream, toHttpError } from "$lib/api/load";
import type { RepoRecord } from "$lib/api/records";
import { resolveRepoByName, resolveRepoByRepoDid } from "$lib/api/repo";
import { didFromUri } from "$lib/api/uri";
import { pointsAtLiar } from "$lib/migration/status";
import { getConfig } from "$lib/server/config";
import type { BobbinContext } from "$lib/api/client";
import type { KnotInfo, RepoCounts, RepoInfo, RepoSource } from "$lib/components/repo/types";
import type { LayoutServerLoad } from "./$types";

const FALLBACK_BRANCH = "main";

const resolveSource = async (
	ctx: BobbinContext,
	upstream: RepoRecord["source"]
): Promise<RepoSource | null> => {
	if (!upstream || !("did" in upstream)) return null;
	// a fork whose source is gone still renders, just without the attribution
	const source = await resolveRepoByRepoDid(ctx, upstream.did);
	return source && { ownerHandle: source.owner, name: source.name };
};

// the layout reset also cuts us off from `[handle]/+layout.ts`, so identity gets
// resolved again here
export const load: LayoutServerLoad = async (event) => {
	const parent = await event.parent();
	const identifier = decodeURIComponent(event.params.handle);
	const name = decodeURIComponent(event.params.repo);

	// rejects bare words so unrelated paths 404 instead of resolving as actors
	if (!isDid(identifier) && !isHandle(identifier)) {
		error(404, "Not found");
	}

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const viewerDid = parent.auth?.did;

	// server awaits for 404s and redirects, client navigation streams for instant commit
	const resolved = (async () => {
		const doc = await resolveMiniDoc(ctx, identifier).catch(async (cause) => {
			if (isDid(identifier)) {
				const repo = await resolveRepoByRepoDid(ctx, identifier);
				if (repo) {
					const prefix = `/${event.params.handle}`;
					const remainder = event.url.pathname.startsWith(prefix)
						? event.url.pathname.slice(prefix.length)
						: "";
					redirect(307, `/${repo.owner}/${repo.name}${remainder}${event.url.search}`);
				}
			}
			return toHttpError(cause, "Could not resolve user");
		});
		const view = await resolveRepoByName(ctx, doc.did, name).catch((cause) =>
			toHttpError(cause, "Could not load repository")
		);
		if (!view) error(404, `${doc.handle}/${name} does not exist`);

		const record = view.value;
		const repoDid = didFromUri(view.uri);
		const knot = view.knot ?? "";
		const git = gitTarget(parent.publicConfig, { uri: view.uri, repoDid }, event.fetch);

		const repo: RepoInfo = {
			uri: view.uri,
			rkey: record.declaration.name.toLowerCase(),
			name: record.declaration.name,
			ownerDid: doc.did,
			ownerHandle: doc.handle,
			repoDid,
			knot,
			spindle: record.spindle,
			description: record.description,
			createdAt: record.createdAt,
			website: record.website,
			topics: record.topics,
			importSource: record.source && "uri" in record.source ? record.source.uri : undefined,
			defaultBranch: stream(
				resolveDefaultBranch(git)
					.then((branch) => branch ?? FALLBACK_BRANCH)
					.catch(() => FALLBACK_BRANCH)
			)
		};

		return {
			repo,
			record,
			canonical: doc.handle && !doc.handle.endsWith(".invalid") ? doc.handle : null
		};
	})();

	// stream at creation, a rejection on the server kills node before the return runs
	const repoPromise = stream(resolved.then(({ repo }) => repo));

	const countsPromise = stream(
		resolved.then(({ repo }) => {
			const repoDid = repo.repoDid;
			return parallel({
				stars: repoDid
					? count(ctx, "sh.tangled.feed.countStars", repoDid).catch(() => null)
					: Promise.resolve(null),
				issues: repoDid
					? count(ctx, "sh.tangled.repo.countIssues", repoDid, { state: "open" }).catch(
							() => null
						)
					: Promise.resolve(null),
				pulls: repoDid
					? count(ctx, "sh.tangled.repo.countPulls", repoDid, { status: "open" }).catch(
							() => null
						)
					: Promise.resolve(null),
				forks: repoDid
					? count(ctx, "sh.tangled.repo.countForks", repoDid).catch(() => null)
					: Promise.resolve(null)
			}).then((stats): RepoCounts => ({
				stars: stats.stars?.distinctAuthors ?? 0,
				issues: stats.issues?.count ?? 0,
				pulls: stats.pulls?.count ?? 0,
				forks: stats.forks?.count ?? 0
			}));
		})
	);

	const viewerStarPromise = stream(
		resolved.then(({ repo }) =>
			viewerDid && repo.repoDid
				? getStarRkey(ctx, viewerDid, repo.repoDid).catch(() => null)
				: null
		)
	);

	const viewerSubscriptionPromise = stream(
		resolved.then(({ repo }) =>
			viewerDid && repo.repoDid
				? getSubscriptionRkey(ctx, viewerDid, repo.repoDid).catch(() => null)
				: null
		)
	);

	const { liarKnotUrl } = getConfig(event.platform);
	const knotInfoPromise = stream(
		resolved.then(async ({ repo }): Promise<KnotInfo> => {
			// TODO(pre-1.0): drop once every repo has a did
			if (!repo.repoDid) {
				return { needsUpgrade: null };
			}
			if (liarKnotUrl) {
				const doc = await resolveMiniDoc(ctx, repo.repoDid).catch(() => null);
				if (doc && pointsAtLiar(doc.pds, liarKnotUrl)) {
					return { needsUpgrade: "liar-knot" };
				}
			}
			// TODO: call `org.tangled.knot.describeKnot` to fetch capabilities
			// return { needsUpgrade: "knot-missing-capabilities", capabilities: [...] }
			return { needsUpgrade: null };
		})
	);

	const sourcePromise = stream(resolved.then(({ record }) => resolveSource(ctx, record.source)));

	const viewerAccessPromise = stream(
		resolved.then(({ repo }) => resolveRepoAccess(ctx, repo, viewerDid).catch(() => NO_ACCESS))
	);

	if (!event.isDataRequest || isDid(identifier)) {
		const { repo, canonical } = await resolved;
		if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
			redirect(307, `/${canonical}/${event.params.repo}${event.url.search}`);
		}
		// race stats for the crawler og card without blocking ssr on cold knots,
		// and untrack the route read so tab switches don't re-run this layout
		const raceCounts = async (): Promise<RepoCounts | null> => {
			if (!event.untrack(() => event.route.id === "/[handle]/[repo]")) return null;
			const timeout = new Promise<null>((resolve) => setTimeout(() => resolve(null), 300));
			return Promise.race([orNull(countsPromise), timeout]);
		};
		const [counts, viewer] = await Promise.all([
			raceCounts(),
			hold(
				{
					viewerStarRkey: viewerStarPromise,
					viewerSubscriptionRkey: viewerSubscriptionPromise
				},
				event
			)
		]);
		return settle(
			{
				repo,
				counts: counts ?? countsPromise,
				...viewer,
				viewerAccess: viewerAccessPromise,
				source: sourcePromise,
				knotInfo: knotInfoPromise
			},
			event
		);
	}

	await early(event, resolved);

	return settle(
		{
			repo: repoPromise,
			counts: countsPromise,
			viewerStarRkey: viewerStarPromise,
			viewerSubscriptionRkey: viewerSubscriptionPromise,
			viewerAccess: viewerAccessPromise,
			source: sourcePromise,
			knotInfo: knotInfoPromise
		},
		event
	);
};
