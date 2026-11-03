export const DISCUSSION_WIDTH = 336;
export const DISCUSSION_MIN_WIDTH = 336;
export const DISCUSSION_MAX_WIDTH = 800;
export const DISCUSSION_WIDTH_COOKIE = "tangled.pullDiscussionWidth";
const YEAR = 60 * 60 * 24 * 365;

export const parseDiscussionWidth = (raw: string | undefined): number => {
	const width = Number(raw);
	return width >= DISCUSSION_MIN_WIDTH && width <= DISCUSSION_MAX_WIDTH
		? width
		: DISCUSSION_WIDTH;
};

export const saveDiscussionWidth = (width: number) => {
	document.cookie = `${DISCUSSION_WIDTH_COOKIE}=${width}; path=/; max-age=${YEAR}; samesite=lax`;
};
