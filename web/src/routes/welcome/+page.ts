import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { viewerUriOf } from "$lib/api/enrich";
import {
	getTrendingWithViewerState,
	TRENDING_FOLLOW_SOURCE,
	TRENDING_STAR_SOURCE
} from "$lib/api/profile";
import { httpStatusFor, toHttpError } from "$lib/api/load";
import { getProfile } from "$lib/api/records";
import { listPubKeys, sshFingerprint } from "$lib/api/settings";
import { rkeyFromUri } from "$lib/api/uri";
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
			keys: welcomeKeys,
			people: trending.people
				.filter((profile) => profile.did !== viewer)
				.slice(0, 4)
				.map((profile) => {
					const following = viewerUriOf(
						trendingData,
						profile.did,
						TRENDING_FOLLOW_SOURCE
					);
					return {
						...toPerson(profile),
						viewerFollowRkey: following ? rkeyFromUri(following) : null
					};
				}),
			repos: trending.repos.slice(0, 4).map((repo) => {
				const star = viewerUriOf(trendingData, repo.did, TRENDING_STAR_SOURCE);
				return {
					...toRepoCard(repo),
					viewerStarRkey: star ? rkeyFromUri(star) : null
				};
			})
		};
	} catch (cause) {
		toHttpError(cause, "Could not load onboarding data");
	}
};
