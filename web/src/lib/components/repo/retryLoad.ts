import { repeatWithBackoff } from "#lib/sleep.ts";

export const retryRepoLoad = (
	run: (signal: AbortSignal) => Promise<void>,
	{ notBefore, onExpired }: { notBefore?: () => number; onExpired?: () => void } = {}
): (() => void) => {
	const controller = new AbortController();
	const { signal } = controller;
	void repeatWithBackoff(() => run(signal).catch(() => {}), 120_000, {
		minDelayMs: 1_000,
		maxDelayMs: 10_000,
		notBefore,
		signal
	}).then(() => {
		if (!signal.aborted) onExpired?.();
	});
	return () => controller.abort();
};
