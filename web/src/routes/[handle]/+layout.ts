import { browser, dev } from "$app/environment";
import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import type { MiniDoc } from "$lib/api/identity";
import { getProfile, type ProfileRecord } from "$lib/api/records";
import { enrich, countOf, targetAll, viewerRkeyOf } from "$lib/api/enrich";
import {
	FOLLOWER_COUNT,
	FOLLOWING_COUNT,
	FOLLOW_VIEWER,
	REPO_COUNT,
	STARRED_COUNT,
	STRING_COUNT,
	VOUCH_COUNT
} from "$lib/api/descriptors";
import { httpStatusFor, settle, stream, toHttpError } from "$lib/api/load";
import { isDid, isHandle } from "@atcute/lexicons/syntax";
import { ClientResponseError } from "$lib/api/client";
import { getViewerVouch } from "$lib/api/graph";
import { resolveRepoByRepoDid } from "$lib/api/repo";
import type { ProfileCounts, DirectVouch } from "$lib/components/profile/types";
import type { LayoutLoad } from "./$types";

const PROFILE_COUNTS = [
	REPO_COUNT,
	STRING_COUNT,
	STARRED_COUNT,
	FOLLOWER_COUNT,
	FOLLOWING_COUNT,
	VOUCH_COUNT
];

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const identifier = decodeURIComponent(event.params.handle);

	// rejects bare words so unrelated paths 404 instead of resolving as actors
	if (!isDid(identifier) && !isHandle(identifier)) {
		error(404, "Not found");
	}

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const viewerDid = parent.auth?.did;
	const previewOrganization = dev && event.url.searchParams.get("preview") === "organization";

	// server awaits for 404s and redirects, client navigation streams for instant commit
	const resolved = (async () => {
		const enriched = await enrich<MiniDoc>(ctx, {
			xrpc: "blue.microcosm.identity.resolveMiniDoc",
			params: { identifier },
			enrich: targetAll([...PROFILE_COUNTS, FOLLOW_VIEWER], ["did"]),
			viewer: viewerDid
		}).catch(async (cause) => {
			if (isDid(identifier)) {
				const repo = await resolveRepoByRepoDid(ctx, identifier);
				if (repo) {
					redirect(307, `/${repo.owner}/${repo.name}${event.url.search}`);
				}
			}
			return toHttpError(cause, "Could not resolve user");
		});
		const doc = enriched.output;
		const did = doc.did;

		const counts: ProfileCounts = {
			repos: countOf(enriched.data, did, REPO_COUNT),
			strings: countOf(enriched.data, did, STRING_COUNT),
			stars: countOf(enriched.data, did, STARRED_COUNT),
			followers: countOf(enriched.data, did, FOLLOWER_COUNT),
			following: countOf(enriched.data, did, FOLLOWING_COUNT),
			vouches: countOf(enriched.data, did, VOUCH_COUNT)
		};

		return {
			identity: { did, handle: doc.handle },
			counts,
			viewerFollowRkey:
				viewerDid && viewerDid !== did
					? viewerRkeyOf(enriched.data, did, FOLLOW_VIEWER)
					: null,
			canonical: doc.handle && !doc.handle.endsWith(".invalid") ? doc.handle : null
		};
	})();

	// stream at creation, a rejection on the server kills node before the return runs
	const identityPromise = stream(resolved.then(({ identity }) => identity));
	const countsPromise = stream(resolved.then(({ counts }) => counts));
	const followPromise = stream(resolved.then(({ viewerFollowRkey }) => viewerFollowRkey));

	const profilePromise = stream(
		resolved.then(async ({ identity }): Promise<ProfileRecord | null> => {
			const profile = await getProfile(ctx, identity.did)
				.then((view) => view.value)
				.catch((cause) => {
					if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404)
						return null;
					return toHttpError(cause, "Could not load profile");
				});
			if (!previewOrganization) return profile;
			return {
				...(profile ?? { $type: "sh.tangled.actor.profile", bluesky: false }),
				isOrganization: true
			};
		})
	);

	// direct vouch is public so it loads here, network vouches require viewer auth client-side
	const vouchPromise = stream(
		resolved.then(({ identity }): Promise<DirectVouch | null> | null =>
			viewerDid && identity.did !== viewerDid
				? getViewerVouch(ctx, viewerDid, identity.did).catch(() => null)
				: null
		)
	);

	const notJoinedPromise = stream(
		Promise.all([profilePromise, countsPromise]).then(
			([profile, counts]) => !profile && Object.values(counts).every((n) => n === 0)
		)
	);

	if (!browser || isDid(identifier)) {
		const { identity, canonical } = await resolved;
		if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
			redirect(307, `/${canonical}${event.url.search}`);
		}
		return settle({
			identity,
			profile: profilePromise,
			counts: countsPromise,
			viewerFollowRkey: followPromise,
			viewerVouch: vouchPromise,
			notJoined: notJoinedPromise
		});
	}

	return settle({
		identity: identityPromise,
		profile: profilePromise,
		counts: countsPromise,
		viewerFollowRkey: followPromise,
		viewerVouch: vouchPromise,
		notJoined: notJoinedPromise
	});
};
