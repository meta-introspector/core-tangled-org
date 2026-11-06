// converts log frames into step cards and line rows

import { AnsiUp } from "ansi_up";
import type { LogFrame } from "#lib/api/spindleLogs.ts";
import type { PipelineStatus } from "#lib/components/repo/types.ts";
import { isLive, STATUS_LABELS } from "#lib/components/repo/pipelines/pipeline.ts";
import { plural } from "#lib/format.ts";

export interface LogStep {
	id: number;
	name: string;
	command?: string;
	// runner-injected steps fold by default
	system: boolean;
	startedAt: number;
	finishedAt?: number;
	outcome?: "success" | "failed";
	// ansi resolved to html
	lines: string[];
}

const stamp = (time: string): number => Date.parse(time);

const ENTITIES: Record<string, string> = {
	"&amp;": "&",
	"&lt;": "<",
	"&gt;": ">",
	"&quot;": '"',
	"&#x27;": "'"
};

export const htmlText = (html: string): string =>
	html
		.replace(/<[^>]*>/g, "")
		.replace(/&(?:amp|lt|gt|quot|#x27);/g, (entity) => ENTITIES[entity]);

const newAnsi = (): AnsiUp => {
	const ansi = new AnsiUp();
	// use classes so colors adapt to theme
	ansi.use_classes = true;
	return ansi;
};

// accumulates a workflow log stream
export interface LogAccumulator {
	steps: LogStep[];
	push: (frame: LogFrame) => boolean;
}

// accumulates a workflow log stream
export const createLogAccumulator = (): LogAccumulator => {
	const steps: LogStep[] = [];
	const byId = new Map<number, LogStep>();
	const ansi = new Map<number, AnsiUp>();

	const getOrCreateStep = (id: number, time: string): LogStep => {
		let step = byId.get(id);
		if (step) return step;

		step = { id, name: `Step ${id}`, system: false, startedAt: stamp(time), lines: [] };
		byId.set(id, step);
		steps.push(step);
		return step;
	};

	return {
		steps,
		push(frame: LogFrame): boolean {
			if (frame.kind === "control") {
				const c = frame.control;
				const step = getOrCreateStep(c.step, c.time);
				if (c.status === "start") {
					step.name = c.content;
					step.command = c.command;
					step.system = c.kind === "system";
					step.startedAt = stamp(c.time);
					return true;
				}
				if (c.status === "end") {
					step.finishedAt = stamp(c.time);
					step.outcome = c.outcome;
					return true;
				}
				return false;
			}
			if (frame.kind === "data") {
				const d = frame.data;
				const step = getOrCreateStep(d.step, d.time);
				let converter = ansi.get(step.id);
				if (!converter) {
					converter = newAnsi();
					ansi.set(step.id, converter);
				}
				step.lines.push(converter.ansi_to_html(d.content.replace(/\n$/, "")));
				return true;
			}
			return false;
		}
	};
};

export type LogRow =
	| { kind: "step"; step: LogStep }
	| { kind: "command"; step: LogStep; command: string }
	| { kind: "line"; step: LogStep; html: string; number: number }
	// gap between step cards
	| { kind: "gap"; stepId: number };

// flattens steps into virtualized rows
export const toRows = (steps: LogStep[], collapsed: ReadonlySet<number>): LogRow[] => {
	const rows: LogRow[] = [];
	for (const step of steps) {
		if (rows.length > 0) rows.push({ kind: "gap", stepId: step.id });
		rows.push({ kind: "step", step });
		if (collapsed.has(step.id)) continue;
		if (step.command) rows.push({ kind: "command", step, command: step.command });
		for (let i = 0; i < step.lines.length; i++) {
			rows.push({ kind: "line", step, html: step.lines[i], number: i + 1 });
		}
	}
	return rows;
};

// reports if a row is the last in its step card
export const isLastRow = (rows: readonly LogRow[], index: number): boolean =>
	index === rows.length - 1 || rows[index + 1].kind === "gap";

// stable key for virtualizer row heights
export const rowKey = (row: LogRow): string => {
	switch (row.kind) {
		case "step":
			return `step:${row.step.id}`;
		case "command":
			return `command:${row.step.id}`;
		case "line":
			return `line:${row.step.id}:${row.number}`;
		case "gap":
			return `gap:${row.stepId}`;
	}
};

export type StepStatus = "pending" | "active" | "done" | "error";

export const stepStatuses = (steps: LogStep[], workflow: PipelineStatus): StepStatus[] => {
	if (steps.length === 0) return [];
	const last = steps.length - 1;

	if (steps.some((step) => step.outcome)) {
		return steps.map((step, i) => {
			if (step.outcome === "failed") return "error";
			if (step.finishedAt || i !== last) return "done";
			if (isLive(workflow)) return "active";
			return workflow === "success" ? "done" : "error";
		});
	}

	if (isLive(workflow)) {
		return steps.map((step, i) => (step.finishedAt || i !== last ? "done" : "active"));
	}

	if (workflow === "success") return steps.map(() => "done");

	return steps.map((_, i) => (i === last ? "error" : "done"));
};

export const narrate = (steps: LogStep[], workflow: PipelineStatus): string => {
	if (steps.length === 0) return isLive(workflow) ? "Waiting for the spindle" : "";

	const statuses = stepStatuses(steps, workflow);

	const activeIndex = statuses.indexOf("active");
	if (activeIndex !== -1) {
		return `${steps[activeIndex].name}, step ${activeIndex + 1} of ${steps.length}`;
	}

	const errorIndex = statuses.indexOf("error");
	if (errorIndex !== -1) {
		// a step can report its failure before the workflow status catches up
		const label = isLive(workflow) ? STATUS_LABELS.failed : STATUS_LABELS[workflow];
		return `${label} at ${steps[errorIndex].name}`;
	}

	if (workflow === "success" && statuses.every((status) => status === "done")) {
		return `All ${steps.length} ${plural(steps.length, "step", "steps")} complete`;
	}

	return "";
};
