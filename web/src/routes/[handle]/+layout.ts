import { browser } from "$app/env";
import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { canonicalHandle, type MiniDoc } from "#lib/api/identity.ts";
import { enrich, countOf, target, targetAll, viewerRkeyOf } from "#lib/api/enrich.ts";
import {
	ACCOUNT_MODERATION,
	accountModerationOf,
	getLabeledProfile,
	profileModeration
} from "#lib/api/moderationLabels.ts";
import {
	FOLLOWER_COUNT,
	FOLLOWING_COUNT,
	FOLLOW_VIEWER,
	MEMBER_COUNT,
	REPO_COUNT,
	STARRED_COUNT,
	STRING_COUNT,
	VOUCH_COUNT
} from "#lib/api/descriptors.ts";
import { httpStatusFor, settle, stream, toHttpError } from "#lib/api/load.ts";
import { isDid, isHandle } from "@atcute/lexicons/syntax";
import { ClientResponseError } from "#lib/api/client.ts";
import { resolveRepoByRepoDid } from "#lib/api/repo.ts";
import type { ProfileCounts } from "#lib/components/profile/types.ts";
import type { LayoutLoad } from "./$types";

const PROFILE_COUNTS = [
	REPO_COUNT,
	STRING_COUNT,
	STARRED_COUNT,
	FOLLOWER_COUNT,
	FOLLOWING_COUNT,
	VOUCH_COUNT,
	MEMBER_COUNT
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

	// server awaits for 404s and redirects, client navigation streams for instant commit
	const resolved = (async () => {
		const enriched = await enrich<MiniDoc>(ctx, {
			xrpc: "blue.microcosm.identity.resolveMiniDoc",
			params: { identifier },
			enrich: [
				...targetAll([...PROFILE_COUNTS, FOLLOW_VIEWER], ["did"]),
				target(ACCOUNT_MODERATION, ["did"])
			],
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
			vouches: countOf(enriched.data, did, VOUCH_COUNT),
			members: countOf(enriched.data, did, MEMBER_COUNT)
		};

		return {
			identity: { did, handle: doc.handle },
			counts,
			viewerFollowRkey:
				viewerDid && viewerDid !== did
					? viewerRkeyOf(enriched.data, did, FOLLOW_VIEWER)
					: null,
			accountModeration: accountModerationOf(enriched.data, did),
			canonical: canonicalHandle(doc.handle)
		};
	})();

	// stream at creation, a rejection on the server kills node before the return runs
	const identityPromise = stream(resolved.then(({ identity }) => identity));
	const countsPromise = stream(resolved.then(({ counts }) => counts));
	const followPromise = stream(resolved.then(({ viewerFollowRkey }) => viewerFollowRkey));

	const profileView = resolved.then(({ identity }) =>
		getLabeledProfile(ctx, identity.did).catch((cause) => {
			if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404)
				return undefined;
			return toHttpError(cause, "Could not load profile");
		})
	);
	const profilePromise = stream(profileView.then((view) => view?.output.value ?? null));

	const moderationPromise = stream(
		Promise.all([resolved, profileView]).then(([{ accountModeration }, view]) =>
			profileModeration(accountModeration, view)
		)
	);

	const notJoinedPromise = stream(
		Promise.all([profilePromise, countsPromise]).then(
			([profile, { repos, strings, stars, following }]) =>
				!profile && repos + strings + stars + following === 0
		)
	);

	if (!browser) {
		const { identity, canonical } = await resolved;
		if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
			const suffix = event.url.pathname.split("/").slice(2).join("/");
			redirect(307, `/${canonical}${suffix ? `/${suffix}` : ""}${event.url.search}`);
		}
		return settle({
			identity,
			profile: profilePromise,
			counts: countsPromise,
			viewerFollowRkey: followPromise,
			notJoined: notJoinedPromise,
			moderation: moderationPromise
		});
	}

	return settle({
		identity: identityPromise,
		profile: profilePromise,
		counts: countsPromise,
		viewerFollowRkey: followPromise,
		notJoined: notJoinedPromise,
		moderation: moderationPromise
	});
};
