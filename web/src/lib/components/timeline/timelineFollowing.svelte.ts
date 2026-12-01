import { page } from "$app/state";
import {
	parseFollowing,
	TIMELINE_FOLLOWING_COOKIE
} from "#lib/components/timeline/timelineFollowing.ts";

let chosen = $state<boolean>();

type FollowingUrl = { searchParams: Pick<URLSearchParams, "get"> };

const urlFollowing = (url: FollowingUrl) => parseFollowing(url.searchParams.get("following"));

export const followingOnlyAt = (url: FollowingUrl): boolean =>
	urlFollowing(url) ?? chosen ?? page.data.timelineFollowing ?? true;

export const rememberFollowing = (url: FollowingUrl): void => {
	const following = urlFollowing(url);
	if (following === undefined) return;
	chosen = following;
	document.cookie = `${TIMELINE_FOLLOWING_COOKIE}=${following}; path=/; max-age=31536000; samesite=lax`;
};
