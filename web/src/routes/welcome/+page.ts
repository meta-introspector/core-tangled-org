import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { FOLLOW_VIEWER, STAR_VIEWER } from "#lib/api/descriptors.ts";
import { viewerRkeyOf } from "#lib/api/enrich.ts";
import { getTrendingWithViewerState } from "#lib/api/profile.ts";
import { httpStatusFor, toHttpError } from "#lib/api/load.ts";
import { getProfile } from "#lib/api/records.ts";
import { listPubKeys, sshFingerprint } from "#lib/api/settings.ts";
import { toPerson, toRepoCard } from "#lib/components/timeline/mappers.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const viewer = parent.auth?.did;
	if (!viewer) redirect(307, "/login?return_url=%2Fwelcome");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const profile = await getProfile(ctx, viewer).catch((cause) => {
		if (httpStatusFor(cause) === 404) return null;
		throw cause;
	});

	try {
		const [keys, enrichedTrending] = await Promise.all([
			listPubKeys(ctx, viewer),
			getTrendingWithViewerState(ctx, viewer)
		]);
		const { output: trending, data: trendingData } = enrichedTrending;
		const welcomeKeys = await Promise.all(
			keys.map(async ({ rkey, value }) => ({
				rkey,
				name: value.name,
				fingerprint: (await sshFingerprint(value.publicKey)) ?? undefined,
				createdAt: value.createdAt
			}))
		);

		return {
			profile,
			keys: welcomeKeys,
			people: trending.people
				.filter((profile) => profile.did !== viewer)
				.slice(0, 4)
				.map((profile) => ({
					...toPerson(profile),
					viewerFollowRkey: viewerRkeyOf(trendingData, profile.did, FOLLOW_VIEWER) ?? null
				})),
			repos: trending.repos.slice(0, 4).map((repo) => ({
				...toRepoCard(repo),
				viewerStarRkey: viewerRkeyOf(trendingData, repo.did, STAR_VIEWER) ?? null
			}))
		};
	} catch (cause) {
		toHttpError(cause, "Could not load onboarding data");
	}
};
