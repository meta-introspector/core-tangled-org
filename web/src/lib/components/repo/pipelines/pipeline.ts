// mirrors the helpers on types.Pipeline in types/pipeline.go

import type {
	PipelineStatus,
	PipelineSummary,
	PipelineTriggerKind
} from "$lib/components/repo/types";

/** the trigger tabs */
export type PipelineFilter = "all" | PipelineTriggerKind;

/** what search looks at. a real bobbin query has to cover the same fields. */
export const matchesQuery = (pipeline: PipelineSummary, query: string): boolean => {
	const needle = query.trim().toLowerCase();
	if (!needle) return true;

	const haystack = [
		pipeline.sha,
		pipeline.trigger.kind === "manual" ? "manual dispatch" : pipeline.trigger.targetRef,
		pipeline.trigger.kind === "pull_request" ? pipeline.trigger.sourceLabel : "",
		...pipeline.workflows.map((workflow) => workflow.name)
	];
	return haystack.some((field) => field.toLowerCase().includes(needle));
};

/** the order the breakdown lists statuses in */
export const STATUS_ORDER: PipelineStatus[] = [
	"success",
	"failed",
	"timeout",
	"cancelled",
	"running",
	"pending"
];

export const STATUS_LABELS = {
	pending: "Pending",
	running: "Running",
	success: "Passed",
	failed: "Failed",
	timeout: "Timed out",
	cancelled: "Cancelled"
} satisfies Record<PipelineStatus, string>;

export const statusCounts = (pipeline: PipelineSummary) => {
	const counts = {
		pending: 0,
		running: 0,
		success: 0,
		failed: 0,
		timeout: 0,
		cancelled: 0
	} satisfies Record<PipelineStatus, number>;
	for (const workflow of pipeline.workflows) counts[workflow.status]++;
	return counts;
};

/** one status for the whole run. anything still running wins, so a run still in progress reports running too. */
export const aggregateStatus = (pipeline: PipelineSummary): PipelineStatus => {
	// no workflows yet means no spindle started this run
	if (pipeline.workflows.length === 0) return "pending";

	const counts = statusCounts(pipeline);
	if (counts.running > 0) return "running";
	if (counts.pending > 0) return "pending";
	if (counts.failed > 0) return "failed";
	if (counts.timeout > 0) return "timeout";
	if (counts.cancelled > 0) return "cancelled";
	return "success";
};

/** how many workflows finished. this count does not include pending or running. */
export const finishedCount = (pipeline: PipelineSummary): number => {
	const counts = statusCounts(pipeline);
	return counts.success + counts.failed + counts.timeout + counts.cancelled;
};

/** "2/3" — how many workflows passed, for locations too small for the breakdown */
export const shortSummary = (pipeline: PipelineSummary): string =>
	`${statusCounts(pipeline).success}/${pipeline.workflows.length}`;

/** "2/3 passed, 1/3 failed" */
export const longSummary = (pipeline: PipelineSummary): string => {
	const counts = statusCounts(pipeline);
	const total = pipeline.workflows.length;
	return STATUS_ORDER.filter((status) => counts[status] > 0)
		.map((status) => `${counts[status]}/${total} ${STATUS_LABELS[status].toLowerCase()}`)
		.join(", ");
};

/** sum of the workflows, not wall time across the run */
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

/** if the workflow can still produce log output */
export const isLive = (status: PipelineStatus): boolean =>
	status === "pending" || status === "running";
