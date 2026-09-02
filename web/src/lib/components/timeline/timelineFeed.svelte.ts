import { createBobbinClient } from "$lib/api/client";
import { getAuth } from "$lib/auth.svelte";
import { loadFeed, loadTrendingRepos } from "$lib/components/timeline/load";
import type * as ShTangledFeedGetTimeline from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";
import type { RepoCardData } from "$lib/components/profile/types";

export interface TimelineFeedOptions {
	followingOnly: () => boolean;
	/** set to `() => false` to skip fetching entirely (e.g. marketing page branch of `/`) */
	enabled?: () => boolean;
}

export const createTimelineFeed = (opts: TimelineFeedOptions) => {
	const auth = getAuth();

	let feed = $state<ShTangledFeedGetTimeline.$output["feed"]>([]);
	let trending = $state<RepoCardData[]>([]);
	let loading = $state(true);
	let trendingLoading = $state(true);
	let failed = $state(false);

	const signedIn = $derived(Boolean(auth.currentDid));

	$effect(() => {
		const isEnabled = opts.enabled ? opts.enabled() : true;
		if (!isEnabled || auth.agentPending) return;

		const agent = auth.agent ?? undefined;
		const wantFollowing = opts.followingOnly() && Boolean(auth.currentDid);

		loading = true;
		failed = false;
		let cancelled = false;

		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		loadFeed({ ctx, followingOnly: wantFollowing })
			.then((result) => {
				if (cancelled) return;
				feed = result;
				loading = false;
			})
			.catch(() => {
				if (!cancelled) {
					loading = false;
					failed = true;
				}
			});

		return () => {
			cancelled = true;
		};
	});

	$effect(() => {
		const isEnabled = opts.enabled ? opts.enabled() : true;
		if (!isEnabled || auth.agentPending) return;

		const agent = auth.agent ?? undefined;

		trendingLoading = true;
		let cancelled = false;

		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		loadTrendingRepos(ctx)
			.then((result) => {
				if (cancelled) return;
				trending = result;
				trendingLoading = false;
			})
			.catch(() => {
				if (!cancelled) {
					trendingLoading = false;
				}
			});

		return () => {
			cancelled = true;
		};
	});

	return {
		get feed() {
			return feed;
		},
		get trending() {
			return trending;
		},
		get loading() {
			return loading;
		},
		get trendingLoading() {
			return trendingLoading;
		},
		get failed() {
			return failed;
		},
		get signedIn() {
			return signedIn;
		}
	};
};
