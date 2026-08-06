type PagerState =
	| { kind: "at-page"; page: number }
	| { kind: "loading"; page: number }
	| { kind: "failed"; page: number };

export const pageCount = (total: number, limit: number): number =>
	Math.max(1, Math.ceil(Math.max(total, 0) / limit));

export const discoveredPageCount = (page: number, hasNext: boolean): number =>
	Math.max(1, page + (hasNext ? 1 : 0));

export const createOffsetPager = <T>(
	initial: T[],
	limit: number,
	load: (offset: number) => Promise<T[]>
) => {
	let state = $state<PagerState>({ kind: "at-page", page: 1 });
	let pages = $state<Record<number, T[]>>({ 1: initial });

	const select = async (target: number) => {
		if (state.kind === "loading" || target < 1 || target === state.page) return;

		const currentPage = state.page;
		state = { kind: "loading", page: currentPage };
		try {
			if (!pages[target]) {
				pages = { ...pages, [target]: await load((target - 1) * limit) };
			}
			state = { kind: "at-page", page: target };
		} catch {
			state = { kind: "failed", page: currentPage };
		}
	};

	return {
		get state() {
			return state;
		},
		get items() {
			return pages[state.page] ?? [];
		},
		get hasNext() {
			return (pages[state.page]?.length ?? 0) >= limit;
		},
		select
	};
};
