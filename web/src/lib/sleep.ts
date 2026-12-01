// I uhh.. yeah... good consolidation at least!
export const sleep = (milliseconds: number): Promise<void> => {
	const { promise, resolve } = Promise.withResolvers<void>();
	setTimeout(resolve, milliseconds);
	return promise;
};

export const pollUntil = async (
	ready: () => Promise<boolean>,
	budgetMs: number
): Promise<boolean> => {
	const deadline = Date.now() + budgetMs;
	let delay = 250;
	while (!(await ready())) {
		if (Date.now() + delay >= deadline) return false;
		await sleep(delay);
		delay = Math.min(delay * 2, 2_000);
	}
	return true;
};
