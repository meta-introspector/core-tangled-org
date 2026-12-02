import { afterEach, describe, expect, it, vi } from "vitest";
import { repeatWithBackoff } from "#lib/sleep.ts";

describe("repeatWithBackoff", () => {
	afterEach(() => vi.useRealTimers());

	it("backs off, caps the interval, and stops before its budget expires", async () => {
		vi.useFakeTimers({ now: 0 });
		const calls: number[] = [];
		const result = repeatWithBackoff(
			async () => {
				calls.push(Date.now());
			},
			30_000,
			{ minDelayMs: 1_000, maxDelayMs: 10_000 }
		);
		await vi.advanceTimersByTimeAsync(30_000);
		await expect(result).resolves.toBeUndefined();
		expect(calls).toEqual([1_000, 3_000, 7_000, 15_000, 25_000]);
	});

	it("honors each server wait hint without retrying past the budget", async () => {
		vi.useFakeTimers({ now: 0 });
		let retryAt = 4_000;
		const attempts: number[] = [];
		const result = repeatWithBackoff(
			async () => {
				attempts.push(Date.now());
				retryAt = 21_000;
			},
			20_000,
			{ minDelayMs: 1_000, maxDelayMs: 10_000, notBefore: () => retryAt }
		);
		await vi.advanceTimersByTimeAsync(3_999);
		expect(attempts).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);
		expect(attempts).toEqual([4_000]);
		const expired = vi.fn();
		void result.then(expired);
		await vi.advanceTimersByTimeAsync(15_999);
		expect(expired).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(expired).toHaveBeenCalledOnce();
		expect(attempts).toEqual([4_000]);
	});

	it("cancels a pending retry when its caller goes away", async () => {
		vi.useFakeTimers();
		const controller = new AbortController();
		const run = vi.fn(async () => {});
		const result = repeatWithBackoff(run, 120_000, { signal: controller.signal });
		controller.abort();
		await expect(result).resolves.toBeUndefined();
		expect(run).not.toHaveBeenCalled();
		expect(vi.getTimerCount()).toBe(0);
	});
});
