import { afterEach, describe, expect, it, vi } from "vitest";
import type { PipelineStatus, PipelineSummary } from "#lib/components/repo/types.ts";
import { pollPipelineCollection } from "#lib/components/repo/pipelines/livePipelines.ts";

const pipeline = (status: PipelineStatus): PipelineSummary => ({
	id: "3lz",
	sha: "9f2c1ab4d8e7350f6b1c2d9e4a5b6c7d8e9f0a1b",
	createdAt: "2026-08-24T12:00:00Z",
	trigger: { kind: "manual" },
	workflows: [{ name: "build", status, duration: 0 }]
});

const visible = {
	isHidden: () => false,
	subscribe: () => () => {}
};

afterEach(() => vi.useRealTimers());

describe("pollPipelineCollection", () => {
	it("loads the whole collection every five seconds until it settles", async () => {
		vi.useFakeTimers();
		const updates: PipelineSummary[][] = [];
		const load = vi.fn().mockResolvedValue([pipeline("success")]);
		const stop = pollPipelineCollection(
			[pipeline("running"), pipeline("pending")],
			load,
			(updated) => updates.push(updated),
			{ visibility: visible }
		);

		await vi.advanceTimersByTimeAsync(4_999);
		expect(load).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(load).toHaveBeenCalledOnce();
		expect(load.mock.calls[0][0]).toHaveLength(2);
		expect(updates[0][0].workflows[0].status).toBe("success");
		expect(vi.getTimerCount()).toBe(0);
		stop();
	});

	it("retains a live snapshot and retries after a transient failure", async () => {
		vi.useFakeTimers();
		const load = vi.fn().mockRejectedValue(new Error("offline"));
		const stop = pollPipelineCollection([pipeline("running")], load, () => {}, {
			visibility: visible
		});

		await vi.advanceTimersByTimeAsync(5_000);
		expect(load).toHaveBeenCalledOnce();
		await vi.advanceTimersByTimeAsync(5_000);
		expect(load).toHaveBeenCalledTimes(2);
		stop();
	});

	it("waits while hidden and refreshes immediately when visible", async () => {
		vi.useFakeTimers();
		let hidden = true;
		let visibilityListener = () => {};
		const load = vi.fn().mockResolvedValue([pipeline("running")]);
		const stop = pollPipelineCollection([pipeline("pending")], load, () => {}, {
			visibility: {
				isHidden: () => hidden,
				subscribe: (listener) => {
					visibilityListener = listener;
					return () => {};
				}
			}
		});

		expect(vi.getTimerCount()).toBe(0);
		hidden = false;
		visibilityListener();
		await vi.advanceTimersByTimeAsync(0);
		expect(load).toHaveBeenCalledOnce();
		expect(vi.getTimerCount()).toBe(1);
		stop();
	});

	it("does nothing when every pipeline is already terminal", () => {
		vi.useFakeTimers();
		const load = vi.fn();

		pollPipelineCollection([pipeline("failed")], load, () => {}, { visibility: visible });

		expect(load).not.toHaveBeenCalled();
		expect(vi.getTimerCount()).toBe(0);
	});
});
