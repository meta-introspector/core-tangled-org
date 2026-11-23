import type { Cookies } from "@sveltejs/kit";

const TREE_COOKIE = "tangled.pullTreeOpen";
const DISCUSSION_COOKIE = "tangled.pullDiscussionOpen";
const STICKY_BAR_COOKIE = "tangled.pullStickyBar";
const YEAR = 60 * 60 * 24 * 365;

export type PullPanels = { treeOpen: boolean; discussionOpen: boolean; stickyBar: boolean };

const parseOpen = (raw: string | undefined, fallback: boolean): boolean =>
	raw === "true" ? true : raw === "false" ? false : fallback;

export const cookiePullPanels = (cookies: Pick<Cookies, "get">): PullPanels => ({
	treeOpen: parseOpen(cookies.get(TREE_COOKIE), false),
	discussionOpen: parseOpen(cookies.get(DISCUSSION_COOKIE), true),
	stickyBar: parseOpen(cookies.get(STICKY_BAR_COOKIE), true)
});

const save = (cookie: string, open: boolean) => {
	document.cookie = `${cookie}=${open}; path=/; max-age=${YEAR}; samesite=lax`;
};

export const saveTreeOpen = (open: boolean) => save(TREE_COOKIE, open);

export const saveDiscussionOpen = (open: boolean) => save(DISCUSSION_COOKIE, open);

export const saveStickyBar = (open: boolean) => save(STICKY_BAR_COOKIE, open);
