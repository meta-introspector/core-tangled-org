import type { Cookies } from "@sveltejs/kit";

const TREE_COOKIE = "tangled.pullTreeOpen";
const DISCUSSION_COOKIE = "tangled.pullDiscussionOpen";
const YEAR = 60 * 60 * 24 * 365;

export type PullPanels = { treeOpen: boolean; discussionOpen: boolean };

const parseOpen = (raw: string | undefined, fallback: boolean): boolean =>
	raw === "true" ? true : raw === "false" ? false : fallback;

export const cookiePullPanels = (cookies: Pick<Cookies, "get">): PullPanels => ({
	treeOpen: parseOpen(cookies.get(TREE_COOKIE), false),
	discussionOpen: parseOpen(cookies.get(DISCUSSION_COOKIE), true)
});

const save = (cookie: string, open: boolean) => {
	document.cookie = `${cookie}=${open}; path=/; max-age=${YEAR}; samesite=lax`;
};

export const saveTreeOpen = (open: boolean) => save(TREE_COOKIE, open);

export const saveDiscussionOpen = (open: boolean) => save(DISCUSSION_COOKIE, open);
