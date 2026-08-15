import { describe, expect, it } from "vitest";
import type { LogControl, LogFrame } from "$lib/api/spindleLogs";
import { createLogAccumulator, isLastRow, toRows, type LogStep } from "./logs";

const start = (step: number, name: string, over: Partial<LogControl> = {}): LogFrame => ({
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

const end = (step: number, time: string): LogFrame => ({
	kind: "control",
	control: { time, workflow: "build", step, content: "", status: "end" }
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
		// a control frame with no status only names a step from an earlier frame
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
		// the second "b" line ends the first card, but the gap does not
		expect(isLastRow(rows, 3)).toBe(true);
		expect(isLastRow(rows, 2)).toBe(false);
		expect(isLastRow(rows, rows.length - 1)).toBe(true);
	});
});
