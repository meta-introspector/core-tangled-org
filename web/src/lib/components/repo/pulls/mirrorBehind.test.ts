import { describe, expect, it, vi } from "vitest";
import { ClientResponseError } from "#lib/api/client.ts";
import {
	explainMirrorBehind,
	isMirrorBehind,
	MIRROR_BEHIND_DELAYS,
	mirrorWait,
	retryWhileMirrorBehind
} from "#lib/components/repo/pulls/mirrorBehind.ts";

const xrpcError = (status: number, error: string, message = "") =>
	new ClientResponseError({ status, headers: new Headers(), data: { error, message } });

const behind = () => xrpcError(404, "RevisionNotFound", `commit not found: ${"a".repeat(40)}`);

describe("isMirrorBehind", () => {
	it("matches knotmirror's missing revision and nothing else", () => {
		expect(isMirrorBehind(behind())).toBe(true);
		expect(isMirrorBehind(xrpcError(404, "RepoNotFound"))).toBe(false);
		expect(isMirrorBehind(xrpcError(500, "InternalServerError"))).toBe(false);
		expect(isMirrorBehind(new TypeError("Failed to fetch"))).toBe(false);
	});
});

describe("retryWhileMirrorBehind", () => {
	it("retries while the mirror is behind and returns the first answer", async () => {
		const operation = vi
			.fn<() => Promise<string>>()
			.mockRejectedValueOnce(behind())
			.mockRejectedValueOnce(behind())
			.mockResolvedValue("checked");
		const sleep = vi.fn(async (_ms: number) => {});
		const onBehind = vi.fn();

		await expect(retryWhileMirrorBehind(operation, { sleep, onBehind })).resolves.toBe(
			"checked"
		);
		expect(operation).toHaveBeenCalledTimes(3);
		expect(onBehind).toHaveBeenCalledTimes(2);
		expect(sleep.mock.calls).toEqual([[1_000], [1_000]]);
	});

	it("gives up after about 30s of waiting with the mirror's error", async () => {
		const operation = vi.fn<() => Promise<string>>().mockRejectedValue(behind());
		const sleep = vi.fn(async (_ms: number) => {});

		await expect(retryWhileMirrorBehind(operation, { sleep })).rejects.toSatisfy(
			isMirrorBehind
		);
		expect(operation).toHaveBeenCalledTimes(MIRROR_BEHIND_DELAYS.length + 1);
		const waited = sleep.mock.calls.reduce((total, [ms]) => total + ms, 0);
		expect(waited).toBe(30_000);
		expect(Math.max(...MIRROR_BEHIND_DELAYS)).toBeLessThanOrEqual(4_000);
	});

	it("does not retry other failures", async () => {
		const failure = xrpcError(502, "UpstreamFailed");
		const operation = vi.fn<() => Promise<string>>().mockRejectedValue(failure);
		const sleep = vi.fn(async (_ms: number) => {});

		await expect(retryWhileMirrorBehind(operation, { sleep })).rejects.toBe(failure);
		expect(operation).toHaveBeenCalledTimes(1);
		expect(sleep).not.toHaveBeenCalled();
	});

	it("stops once the check it belongs to is stale", async () => {
		let stale = false;
		const operation = vi.fn<() => Promise<string>>().mockRejectedValue(behind());
		const sleep = vi.fn(async (_ms: number) => {
			stale = true;
		});

		await expect(
			retryWhileMirrorBehind(operation, { sleep, stopped: () => stale })
		).rejects.toSatisfy(isMirrorBehind);
		expect(operation).toHaveBeenCalledTimes(1);
	});
});

describe("mirrorWait", () => {
	it("waits while a check that saw the mirror behind is still retrying", () => {
		expect(mirrorWait({ loading: true, cause: undefined }, true)).toBe("waiting");
	});

	it("stalls once the retries ran out", () => {
		expect(mirrorWait({ loading: false, cause: behind() }, true)).toBe("stalled");
	});

	it("leaves the first check, answers and other failures alone", () => {
		expect(mirrorWait({ loading: true, cause: undefined }, false)).toBeUndefined();
		// a ready or conflicted check: the conflict prop gates the merge, not this
		expect(mirrorWait({ loading: false, cause: undefined }, false)).toBeUndefined();
		expect(
			mirrorWait({ loading: false, cause: xrpcError(500, "InternalServerError") }, true)
		).toBeUndefined();
		expect(
			mirrorWait({ loading: false, cause: new TypeError("Failed to fetch") }, false)
		).toBeUndefined();
	});
});

describe("explainMirrorBehind", () => {
	it("replaces the raw missing commit text with a retryable message", () => {
		const cause = behind();
		const explained = explainMirrorBehind(cause);
		expect(explained).toBeInstanceOf(Error);
		expect((explained as Error).message).toBe(
			"The mirror hasn't caught up with this pull yet, try again in a moment."
		);
		expect((explained as Error).cause).toBe(cause);
	});

	it("passes every other merge failure through", () => {
		const failure = xrpcError(409, "Conflict", "merge conflict");
		expect(explainMirrorBehind(failure)).toBe(failure);
	});
});
