import { describe, expect, it } from "vitest";
import { isFinished } from "#lib/components/repo/pipelines/pipeline.ts";
import type { PipelineStatus, PipelineSummary } from "#lib/components/repo/types.ts";

const run = (...statuses: PipelineStatus[]): PipelineSummary => ({
	id: "3mpipeline",
	sha: "a".repeat(40),
	createdAt: "2026-10-28T05:11:18Z",
	trigger: { kind: "push", targetRef: "main" },
	workflows: statuses.map((status, i) => ({ name: `w${i}.yml`, status, duration: 0 }))
});

describe("isFinished", () => {
	it("holds once every workflow settled, whatever the outcome", () => {
		expect(isFinished(run("success", "failed", "timeout", "cancelled"))).toBe(true);
	});

	it("waits for running, pending and blocked workflows", () => {
		expect(isFinished(run("success", "running"))).toBe(false);
		expect(isFinished(run("pending"))).toBe(false);
		expect(isFinished(run("blocked"))).toBe(false);
	});

	it("is false for a run the spindle has no workflows for yet", () => {
		expect(isFinished(run())).toBe(false);
	});
});
