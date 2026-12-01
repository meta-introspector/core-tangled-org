import type { Cookies } from "@sveltejs/kit";

export const TIMELINE_FOLLOWING_COOKIE = "tangled.timelineFollowing";

export const parseFollowing = (raw: string | null | undefined): boolean | undefined =>
	raw === "true" ? true : raw === "false" ? false : undefined;

export const cookieTimelineFollowing = (cookies: Pick<Cookies, "get">): boolean | undefined =>
	parseFollowing(cookies.get(TIMELINE_FOLLOWING_COOKIE));
