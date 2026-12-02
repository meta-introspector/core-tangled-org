// I uhh.. yeah... good consolidation at least!
export const sleep = (milliseconds: number, signal?: AbortSignal): Promise<void> => {
	if (signal?.aborted) return Promise.resolve();
	const { promise, resolve } = Promise.withResolvers<void>();
	const wake = () => {
		clearTimeout(timer);
		signal?.removeEventListener("abort", wake);
		resolve();
	};
	const timer = setTimeout(wake, milliseconds);
	signal?.addEventListener("abort", wake, { once: true });
	return promise;
};

interface PollOptions {
	minDelayMs?: number;
	maxDelayMs?: number;
	signal?: AbortSignal;
	notBefore?: () => number;
}

const pollWithBackoff = async (
	ready: () => Promise<boolean>,
	budgetMs: number,
	waitFirst: boolean,
	{ minDelayMs = 250, maxDelayMs = 2_000, signal, notBefore }: PollOptions = {}
): Promise<boolean> => {
	const deadline = Date.now() + budgetMs;
	let delay = minDelayMs;
	if (!waitFirst && !signal?.aborted && (await ready())) return true;
	while (!signal?.aborted) {
		const now = Date.now();
		const wait = Math.max(delay, (notBefore?.() ?? 0) - now);
		if (now + wait >= deadline) {
			if (waitFirst && now < deadline) await sleep(deadline - now, signal);
			return false;
		}
		await sleep(wait, signal);
		if (signal?.aborted || Date.now() >= deadline) return false;
		if (await ready()) return true;
		delay = Math.min(delay * 2, maxDelayMs);
	}
	return false;
};

export const pollUntil = (ready: () => Promise<boolean>, budgetMs: number): Promise<boolean> =>
	pollWithBackoff(ready, budgetMs, false);

export const repeatWithBackoff = async (
	run: () => Promise<unknown>,
	budgetMs: number,
	options: PollOptions
): Promise<void> => {
	await pollWithBackoff(
		async () => {
			await run();
			return false;
		},
		budgetMs,
		true,
		options
	);
};
