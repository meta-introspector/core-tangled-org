import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { FOLLOW_VIEWER, STAR_VIEWER } from "$lib/api/descriptors";
import { viewerRkeyOf } from "$lib/api/enrich";
import { getTrendingWithViewerState } from "$lib/api/profile";
import { httpStatusFor, toHttpError } from "$lib/api/load";
import { getProfile } from "$lib/api/records";
import { repoCreationOptions } from "$lib/api/repoCreationOptions";
import { listPubKeys, sshFingerprint } from "$lib/api/settings";
import { toPerson, toRepoCard } from "$lib/components/timeline/mappers";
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

	const knots = repoCreationOptions(parent, event.fetch).knots;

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
				fingerprint: (await sshFingerprint(value.key)) ?? undefined,
				createdAt: value.createdAt
			}))
		);

		return {
			profile,
			knots,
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
