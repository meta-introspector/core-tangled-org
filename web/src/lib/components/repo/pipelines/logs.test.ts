import { describe, expect, it } from "vitest";
import type { LogFrame } from "#lib/api/spindleLogs.ts";
import {
	createLogAccumulator,
	htmlText,
	isLastRow,
	narrate,
	stepStatuses,
	toRows,
	type LogStep
} from "#lib/components/repo/pipelines/logs.ts";

const start = (step: number, name: string, over: Record<string, unknown> = {}): LogFrame => ({
	kind: "control",
	control: {
		time: "2026-08-06T12:00:00Z",
		workflow: "build",
		step,
		content: name,
		status: "start",
		...over
	}
});

const end = (step: number, time: string, outcome?: "success" | "failed"): LogFrame => ({
	kind: "control",
	control: { time, workflow: "build", step, content: "", status: "end", outcome }
});

const line = (step: number, content: string): LogFrame => ({
	kind: "data",
	data: { time: "2026-08-06T12:00:01Z", workflow: "build", step, content, stream: "stdout" }
});

const drain = (frames: LogFrame[]): LogStep[] => {
	const accumulator = createLogAccumulator();
	for (const frame of frames) accumulator.push(frame);
	return accumulator.steps;
};

describe("LogAccumulator", () => {
	it("opens a step, collects its lines and closes it", () => {
		const steps = drain([
			start(1, "Run tests", { command: "go test ./..." }),
			line(1, "ok\n"),
			line(1, "PASS\n"),
			end(1, "2026-08-06T12:00:30Z")
		]);

		expect(steps).toHaveLength(1);
		expect(steps[0]).toMatchObject({
			id: 1,
			name: "Run tests",
			command: "go test ./...",
			system: false,
			startedAt: Date.parse("2026-08-06T12:00:00Z"),
			finishedAt: Date.parse("2026-08-06T12:00:30Z"),
			lines: ["ok", "PASS"]
		});
	});

	it("marks runner-injected steps so the view can fold them", () => {
		const steps = drain([start(0, "Clone", { kind: "system" }), start(1, "Build")]);
		expect(steps.map((step) => step.system)).toEqual([true, false]);
	});

	it("keeps the step order the spindle sent, not the step ids", () => {
		const steps = drain([start(3, "Third"), start(1, "First")]);
		expect(steps.map((step) => step.name)).toEqual(["Third", "First"]);
	});

	it("keeps a line the runner never wrapped in a step", () => {
		const steps = drain([line(0, "stray\n")]);
		expect(steps).toMatchObject([{ id: 0, name: "Step 0", lines: ["stray"] }]);
	});

	it("renders ansi to classed spans and escapes the text", () => {
		const steps = drain([start(1, "Run"), line(1, "\u001b[31m<boom>\u001b[0m\n")]);
		expect(steps[0].lines[0]).toBe('<span class="ansi-red-fg">&lt;boom&gt;</span>');
	});

	it("carries an unterminated colour across lines, like the terminal would", () => {
		const steps = drain([
			start(1, "Run"),
			line(1, "\u001b[32mstart\n"),
			line(1, "still green\n")
		]);
		expect(steps[0].lines[1]).toBe('<span class="ansi-green-fg">still green</span>');
	});

	it("starts each step from a clean palette", () => {
		const steps = drain([
			start(1, "One"),
			line(1, "\u001b[32mgreen\n"),
			start(2, "Two"),
			line(2, "plain\n")
		]);
		expect(steps[1].lines[0]).toBe("plain");
	});

	it("reports whether a frame changed anything", () => {
		const accumulator = createLogAccumulator();
		expect(accumulator.push(start(1, "Run"))).toBe(true);
		expect(accumulator.push({ kind: "error", error: "Boom", message: "boom" })).toBe(false);
		// a control frame with no status only names a step we already know about
		expect(
			accumulator.push({
				kind: "control",
				control: { time: "2026-08-06T12:00:00Z", workflow: "build", step: 1, content: "" }
			})
		).toBe(false);
	});
});

describe("toRows", () => {
	const steps = drain([
		start(1, "One", { command: "make" }),
		line(1, "a\n"),
		line(1, "b\n"),
		start(2, "Two"),
		line(2, "c\n")
	]);

	it("lays each step out as a header, its command and its lines", () => {
		const rows = toRows(steps, new Set());
		expect(rows.map((row) => row.kind)).toEqual([
			"step",
			"command",
			"line",
			"line",
			"gap",
			"step",
			"line"
		]);
		expect(rows.filter((row) => row.kind === "line").map((row) => row.number)).toEqual([
			1, 2, 1
		]);
	});

	it("drops the body of a collapsed step but keeps its header", () => {
		const rows = toRows(steps, new Set([1]));
		expect(rows.map((row) => row.kind)).toEqual(["step", "gap", "step", "line"]);
	});

	it("closes a card on its last row", () => {
		const rows = toRows(steps, new Set());
		// the second "b" line ends the first card, the gap doesn't
		expect(isLastRow(rows, 3)).toBe(true);
		expect(isLastRow(rows, 2)).toBe(false);
		expect(isLastRow(rows, rows.length - 1)).toBe(true);
	});
});

describe("stepStatuses", () => {
	it("marks closed steps done and the open last step active on a running workflow", () => {
		const steps = drain([start(1, "One"), end(1, "2026-08-06T12:00:10Z"), start(2, "Two")]);
		expect(stepStatuses(steps, "running")).toEqual(["done", "active"]);
	});

	it("marks the last step an error on a failed workflow, even though it has a finishedAt", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "Two"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(stepStatuses(steps, "failed")).toEqual(["done", "error"]);
	});

	it("treats cancelled like failed", () => {
		const steps = drain([start(1, "One"), start(2, "Two"), end(2, "2026-08-06T12:00:20Z")]);
		expect(stepStatuses(steps, "cancelled")).toEqual(["done", "error"]);
	});

	it("treats timeout like failed", () => {
		const steps = drain([start(1, "One"), start(2, "Two"), end(2, "2026-08-06T12:00:20Z")]);
		expect(stepStatuses(steps, "timeout")).toEqual(["done", "error"]);
	});

	it("marks every step done on a successful workflow", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "Two"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(stepStatuses(steps, "success")).toEqual(["done", "done"]);
	});

	it("treats an unclosed step that isn't last as a lost end frame, not the active one", () => {
		const steps = drain([start(1, "One"), start(2, "Two"), start(3, "Three")]);
		expect(stepStatuses(steps, "running")).toEqual(["done", "done", "active"]);
	});

	it("returns an empty list when there are no steps", () => {
		expect(stepStatuses([], "running")).toEqual([]);
	});

	const debugged = () =>
		drain([
			start(3, "build"),
			end(3, "2026-08-06T12:00:10Z", "success"),
			start(4, "deploy"),
			start(6, "Debug shell", { kind: "system" }),
			end(6, "2026-08-06T12:00:20Z"),
			end(4, "2026-08-06T12:00:20Z", "failed")
		]);

	it("marks the step the spindle says failed, not the runner step after it", () => {
		expect(stepStatuses(debugged(), "failed")).toEqual(["done", "error", "done"]);
	});

	it("shows a reported failure while the workflow still says running", () => {
		expect(stepStatuses(debugged(), "running")).toEqual(["done", "error", "done"]);
	});

	it("keeps the open last step active when outcomes are reported", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z", "success"),
			start(2, "Two")
		]);
		expect(stepStatuses(steps, "running")).toEqual(["done", "active"]);
	});

	it("blames an open last step when a reporting run ends badly without saying why", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z", "success"),
			start(2, "Two")
		]);
		expect(stepStatuses(steps, "timeout")).toEqual(["done", "error"]);
	});
});

describe("narrate", () => {
	it("says it's waiting for the spindle when no steps have arrived on a live workflow", () => {
		expect(narrate([], "pending")).toBe("Waiting for the spindle");
	});

	it("says nothing when a settled workflow never produced a step", () => {
		expect(narrate([], "cancelled")).toBe("");
	});

	it("names the active step and its position", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "Run tests")
		]);
		expect(narrate(steps, "running")).toBe("Run tests, step 2 of 2");
	});

	it("names the step that failed", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "Run tests"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(narrate(steps, "failed")).toBe("Failed at Run tests");
	});

	it("names the step a cancelled run was killed on, not a generic failure", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "build the site"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(narrate(steps, "cancelled")).toBe("Cancelled at build the site");
	});

	it("names the step a timed-out run was killed on, not a generic failure", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "build the site"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(narrate(steps, "timeout")).toBe("Timed out at build the site");
	});

	it("says failed, not running, when a step failed before the workflow status caught up", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z", "success"),
			start(2, "deploy"),
			end(2, "2026-08-06T12:00:20Z", "failed")
		]);
		expect(narrate(steps, "running")).toBe("Failed at deploy");
	});

	it("announces completion once every step is done and the workflow succeeded", () => {
		const steps = drain([
			start(1, "One"),
			end(1, "2026-08-06T12:00:10Z"),
			start(2, "Two"),
			end(2, "2026-08-06T12:00:20Z")
		]);
		expect(narrate(steps, "success")).toBe("All 2 steps complete");
	});

	it("keeps the completion sentence singular for a one-step run", () => {
		const steps = drain([start(1, "One"), end(1, "2026-08-06T12:00:10Z")]);
		expect(narrate(steps, "success")).toBe("All 1 step complete");
	});
});

describe("htmlText", () => {
	it("reads back the text ansi_up rendered", () => {
		const steps = drain([
			start(1, "Build"),
			line(1, "\u001b[31merror\u001b[0m: a < b && c > \"d\" 'e'")
		]);
		expect(htmlText(steps[0].lines[0])).toBe("error: a < b && c > \"d\" 'e'");
	});
});
