import type { PipelineSummary } from "#lib/components/repo/types.ts";

const createdAt = "2026-08-04T09:00:00Z";

const shapes: PipelineSummary[] = [
	{
		id: "push",
		sha: "9f2c1ab4d8e7350f6b1c2d9e4a5b6c7d8e9f0a1b",
		createdAt,
		trigger: { kind: "push", targetRef: "master" },
		workflows: [
			{ name: "build", status: "success", duration: 72_000 },
			{ name: "test", status: "running", duration: 0 },
			{ name: "lint", status: "pending", duration: 0 }
		]
	},
	{
		id: "pull",
		sha: "3d7e91c05fa2b8461d0e5c7a9b3f2e1d4c6a8b0f",
		createdAt,
		trigger: { kind: "pull_request", targetRef: "master", sourceLabel: "fix-packfile-timeout" },
		workflows: [
			{ name: "build", status: "success", duration: 124_000 },
			{ name: "test", status: "failed", duration: 391_000 },
			{ name: "lint", status: "success", duration: 41_000 }
		]
	}
];

export const samplePipeline = shapes[0];

export const skeletonPipelines: PipelineSummary[] = Array.from({ length: 25 }, (_, index) => ({
	...shapes[index % shapes.length],
	id: `${shapes[index % shapes.length].id}${index}`
}));
