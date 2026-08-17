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
import { toHttpError, httpStatusFor } from "$lib/api/load";
import { ClientResponseError } from "$lib/api/client";
import { getViewerVouch } from "$lib/api/graph";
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
	if (!identifier.startsWith("did:") && !identifier.includes(".")) {
		error(404, "Not found");
	}

	const ctx = createBobbinClient({ serviceUrl: parent.publicConfig.bobbinUrl, fetch: event.fetch });
	const viewerDid = parent.auth?.did;
	const resolved = await enrich<MiniDoc>(ctx, {
		xrpc: "blue.microcosm.identity.resolveMiniDoc",
		params: { identifier },
		enrich: targetAll([...PROFILE_COUNTS, FOLLOW_VIEWER], ["did"]),
		viewer: viewerDid
	}).catch((cause) => toHttpError(cause, "Could not resolve user"));
	const doc = resolved.output;

	// redirects dids and stale handles to the canonical handle url
	const canonical = doc.handle && !doc.handle.endsWith(".invalid") ? doc.handle : null;
	if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
		redirect(307, `/${canonical}${event.url.search}`);
	}

	const did = doc.did;

	const profile: ProfileRecord | null = await getProfile(ctx, did)
		.then((view) => view.value)
		.catch((cause) => {
			if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404) return null;
			return toHttpError(cause, "Could not load profile");
		});

	const counts: ProfileCounts = {
		repos: countOf(resolved.data, did, REPO_COUNT),
		strings: countOf(resolved.data, did, STRING_COUNT),
		stars: countOf(resolved.data, did, STARRED_COUNT),
		followers: countOf(resolved.data, did, FOLLOWER_COUNT),
		following: countOf(resolved.data, did, FOLLOWING_COUNT),
		vouches: countOf(resolved.data, did, VOUCH_COUNT)
	};
	const viewerFollowRkey =
		viewerDid && viewerDid !== did ? viewerRkeyOf(resolved.data, did, FOLLOW_VIEWER) : null;

	// the viewer's own vouch drives the button state. it's readable without auth
	// via the viewer's own outgoing vouches, so it stays in the server load. the
	// network-vouches list is viewer-scoped and needs a service-auth'd request
	// (bobbin derives the network from the authenticated viewer), so it's fetched
	// client-side in the layout component where the oauth agent is available.
	const viewerVouch: DirectVouch | null =
		viewerDid && did !== viewerDid
			? await getViewerVouch(ctx, viewerDid, did).catch(() => null)
			: null;

	const notJoined = !profile && Object.values(counts).every((n) => n === 0);

	return {
		identity: { did, handle: doc.handle },
		profile,
		counts,
		viewerFollowRkey,
		viewerVouch,
		notJoined
	};
};
