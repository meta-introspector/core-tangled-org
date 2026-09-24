import { browser } from "$app/environment";
import { isDid, isHandle, isResourceUri } from "@atcute/lexicons/syntax";
import { error, redirect } from "@sveltejs/kit";
import { NO_ACCESS, resolveRepoAccess } from "$lib/api/access";
import { createBobbinClient } from "$lib/api/client";
import { count } from "$lib/api/count";
import { REPO_OWNER_DOCS } from "$lib/api/descriptors";
import { authorOf, enrich, target } from "$lib/api/enrich";
import { gitTarget, resolveDefaultBranch } from "$lib/api/gitclient";
import { getStarRkey } from "$lib/api/graph";
import { resolveMiniDoc } from "$lib/api/identity";
import { orNull, parallel, settle, stream, toHttpError } from "$lib/api/load";
import type { RecordView, RepoRecord } from "$lib/api/records";
import { repoNameOf, resolveRepoByName, resolveRepoByRepoDid } from "$lib/api/repo";
import { rkeyFromUri } from "$lib/api/uri";
import type { BobbinContext } from "$lib/api/client";
import type { RepoCounts, RepoInfo, RepoSource } from "$lib/components/repo/types";
import type { LayoutLoad } from "./$types";

const FALLBACK_BRANCH = "main";

const resolveSource = async (
	ctx: BobbinContext,
	uri: string | undefined
): Promise<RepoSource | null> => {
	if (!uri || !isResourceUri(uri)) return null;
	try {
		const page = await enrich<RecordView<RepoRecord>>(ctx, {
			xrpc: "sh.tangled.repo.getRepo",
			params: { repo: uri },
			enrich: [target(REPO_OWNER_DOCS, ["uri"])]
		});
		const view = page.output;
		return {
			ownerHandle: authorOf(page.data, view.uri, REPO_OWNER_DOCS).handle,
			name: repoNameOf(view)
		};
	} catch {
		// a fork whose source is gone still renders, just without the attribution
		return null;
	}
};

// the layout reset also cuts us off from `[handle]/+layout.ts`, so identity gets
// resolved again here
export const load: LayoutLoad = async (event) => {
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
		const repoDid = record.repoDid;
		const git = gitTarget(parent.publicConfig, { uri: view.uri, repoDid }, event.fetch);

		const repo: RepoInfo = {
			uri: view.uri,
			rkey: rkeyFromUri(view.uri),
			name: repoNameOf(view),
			ownerDid: doc.did,
			ownerHandle: doc.handle,
			repoDid,
			knot: record.knot,
			spindle: record.spindle,
			description: record.description,
			createdAt: record.createdAt,
			website: record.website,
			topics: record.topics,
			importSource:
				record.source && !isResourceUri(record.source) ? record.source : undefined,
			labels: record.labels,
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

	const sourcePromise = stream(resolved.then(({ record }) => resolveSource(ctx, record.source)));

	const viewerAccessPromise = stream(
		resolved.then(({ repo }) => resolveRepoAccess(ctx, repo, viewerDid).catch(() => NO_ACCESS))
	);

	if (!browser || isDid(identifier)) {
		const { repo, canonical } = await resolved;
		if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
			redirect(307, `/${canonical}/${event.params.repo}${event.url.search}`);
		}
		// race stats for the crawler og card without blocking ssr on cold knots,
		// and untrack the route read so tab switches don't re-run this layout
		let counts: RepoCounts | null = null;
		if (event.untrack(() => event.route.id === "/[handle]/[repo]")) {
			const timeout = new Promise<null>((resolve) => setTimeout(() => resolve(null), 300));
			counts = await Promise.race([orNull(countsPromise), timeout]);
		}
		return settle({
			repo,
			counts: counts ?? countsPromise,
			viewerStarRkey: viewerStarPromise,
			viewerAccess: viewerAccessPromise,
			source: sourcePromise
		});
	}

	return settle({
		repo: repoPromise,
		counts: countsPromise,
		viewerStarRkey: viewerStarPromise,
		viewerAccess: viewerAccessPromise,
		source: sourcePromise
	});
};
