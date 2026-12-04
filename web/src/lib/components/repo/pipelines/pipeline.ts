import type {
	PipelineStatus,
	PipelineSummary,
	PipelineTriggerKind
} from "#lib/components/repo/types.ts";

export type PipelineFilter = "all" | PipelineTriggerKind;

export const matchesQuery = (pipeline: PipelineSummary, query: string): boolean => {
	const needle = query.trim().toLowerCase();
	if (!needle) return true;

	const haystack = [
		pipeline.sha,
		pipeline.trigger.kind === "manual"
			? `manual dispatch ${pipeline.trigger.targetRef ?? ""}`
			: pipeline.trigger.targetRef,
		pipeline.trigger.kind === "pull_request" ? pipeline.trigger.sourceLabel : "",
		...pipeline.workflows.map((workflow) => workflow.name)
	];
	return haystack.some((field) => field.toLowerCase().includes(needle));
};

export const STATUS_ORDER: PipelineStatus[] = [
	"success",
	"failed",
	"timeout",
	"cancelled",
	"running",
	"pending",
	"blocked"
];

export const STATUS_LABELS: Record<PipelineStatus, string> = {
	blocked: "Awaiting approval",
	pending: "Pending",
	running: "Running",
	success: "Passed",
	failed: "Failed",
	timeout: "Timed out",
	cancelled: "Cancelled"
};

export const statusCounts = (pipeline: PipelineSummary): Record<PipelineStatus, number> => {
	const counts = {
		blocked: 0,
		pending: 0,
		running: 0,
		success: 0,
		failed: 0,
		timeout: 0,
		cancelled: 0
	};
	for (const workflow of pipeline.workflows) counts[workflow.status]++;
	return counts;
};

export const aggregateStatus = (pipeline: PipelineSummary): PipelineStatus => {
	if (pipeline.workflows.length === 0) return "pending";

	const counts = statusCounts(pipeline);
	if (counts.running > 0) return "running";
	if (counts.pending > 0) return "pending";
	if (counts.blocked > 0) return "blocked";
	if (counts.failed > 0) return "failed";
	if (counts.timeout > 0) return "timeout";
	if (counts.cancelled > 0) return "cancelled";
	return "success";
};

export const isWorkflowFinished = (status: PipelineStatus): boolean =>
	status === "success" || status === "failed" || status === "timeout" || status === "cancelled";

export const finishedCount = (pipeline: PipelineSummary): number =>
	pipeline.workflows.filter((workflow) => isWorkflowFinished(workflow.status)).length;

export const isFinished = (pipeline: PipelineSummary): boolean =>
	pipeline.workflows.length > 0 && finishedCount(pipeline) === pipeline.workflows.length;

export const shortSummary = (pipeline: PipelineSummary): string =>
	`${statusCounts(pipeline).success}/${pipeline.workflows.length}`;

export const longSummary = (pipeline: PipelineSummary): string => {
	const counts = statusCounts(pipeline);
	const total = pipeline.workflows.length;
	return STATUS_ORDER.filter((status) => counts[status] > 0)
		.map((status) => `${counts[status]}/${total} ${STATUS_LABELS[status].toLowerCase()}`)
		.join(", ");
};

export const totalDuration = (pipeline: PipelineSummary): number =>
	pipeline.workflows.reduce((sum, workflow) => sum + workflow.duration, 0);

/** the spindle's error, first line only — mirrors WorkflowStatus.ErrorMessage */
export const errorMessage = (error: string): string => error.split("\n", 1)[0];

/** everything under the first line, capped the way the appview caps it */
export const errorDetails = (error: string): string => {
	const lines = error.split("\n").slice(1);
	if (lines.length === 0) return "";
	const capped = lines.slice(0, 15);
	return lines.length > capped.length ? `${capped.join("\n")}\n…` : capped.join("\n");
};

/** whether the workflow can still produce log output */
export const isLive = (status: PipelineStatus): boolean =>
	status === "pending" || status === "running";
