import type {
	Reporter,
	Suite,
	TestCase,
	TestError,
	TestResult,
	TestStep
} from "@playwright/test/reporter";

import path from "node:path";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters, styleText } from "node:util";

import type { CodeLocation, FlowData, ReportData, SpecData, StepData } from "./report/data";
import { writeHar, writeHtmlReport } from "./report/write";

// the stock list names the project and harness/flow.ts:272:2 on every line, which is where every flow is registered

const green = (text: string) => styleText("green", text);
const red = (text: string) => styleText("red", text);
const dim = (text: string) => styleText("dim", text);

const specOf = (test: TestCase) => {
	let suite: Suite | undefined = test.parent;
	while (suite && suite.type !== "file") suite = suite.parent;
	return (suite?.title ?? "").replace(/^.*\//, "").replace(/(\.spec)?\.ts$/, "");
};

const titleOf = (test: TestCase) => test.titlePath().slice(3).join(" › ");

const traceOf = (result: TestResult) =>
	result.attachments.find((attachment) => attachment.name === "trace")?.path;

const seconds = (ms: number) =>
	ms < 60_000 ? `${(ms / 1000).toFixed(1)}s` : `${(ms / 60_000).toFixed(1)}m`;

// the innermost step that threw, which is the one the flow was on
const failedStep = (steps: TestStep[]): string[] => {
	for (const step of steps) {
		if (step.category !== "test.step" || !step.error) continue;
		return [step.title, ...failedStep(step.steps)];
	}
	return [];
};

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const place = (where: string, line: number): CodeLocation | undefined => {
	// esm spec frames give file:// urls, not paths
	const file = where.startsWith("file:") ? fileURLToPath(where) : where;
	const relative = path.relative(root, file);
	// a frame in flow.ts is the loop running every step, not the step
	if (relative === "harness/flow.ts") return undefined;
	return { file: relative.startsWith("..") ? file : relative, line };
};

// flow.ts sets the via param to the helper's file:line
const via = (step: TestStep) => {
	const found = /^(.*):(\d+)$/.exec(String(step.params?.via ?? ""));
	return found ? place(found[1], Number(found[2])) : undefined;
};

// flow.ts and services.ts write this, see record.ts
const recordOf = (step: TestStep): Pick<StepData, "notes" | "exchanges"> => {
	const kept = step.attachments.find((attachment) => attachment.name === "e2e-step")?.body;
	if (!kept) return {};
	try {
		return JSON.parse(kept.toString());
	} catch {
		return {};
	}
};

const subjectOf = (notes: Record<string, unknown> = {}) => {
	const repo = notes.repo as { name?: string } | undefined;
	if (repo?.name) return repo.name;
	const records = Object.entries(notes).filter(
		(entry): entry is [string, { uri: string }] =>
			typeof (entry[1] as { uri?: unknown })?.uri === "string"
	);
	const last = records.at(-1);
	return last && `${last[0].split(".").at(-1)} ${last[1].uri.split("/").at(-1)}`;
};

// render.ts reads this json, so one chatty flow gets capped at 2mb
const FLOW_BUDGET = 2 * 1024 * 1024;

// only top level steps get a location, the nested ones are all services.ts
const stepData = (
	steps: TestStep[],
	start: number,
	budget: { left: number },
	top = false
): StepData[] =>
	steps
		.filter((step) => step.category === "test.step")
		.map((step) => {
			const { notes, exchanges } = recordOf(step);
			const size = JSON.stringify(exchanges ?? []).length;
			const fits = size <= budget.left;
			if (fits) budget.left -= size;
			const params = Object.entries(step.params ?? {}).filter(([key]) => key !== "via");
			return {
				title: step.title,
				subtitle: step.subtitle,
				subject: subjectOf(notes),
				start: step.startTime.getTime() - start,
				duration: step.duration,
				failed: !!step.error,
				...(top && {
					location: step.location && place(step.location.file, step.location.line),
					via: via(step)
				}),
				...(params.length && {
					params: Object.fromEntries(params.map(([k, v]) => [k, String(v)]))
				}),
				...(notes && { notes }),
				...(exchanges?.length &&
					(fits
						? { exchanges }
						: {
								notes: {
									...notes,
									requests: `${exchanges.length} left out, the flow kept 2MB`
								}
							})),
				children: stepData(step.steps, start, budget)
			};
		});

const flowData = (test: TestCase): FlowData => {
	const title = titleOf(test);
	const attempt = test.results.at(-1);
	if (!attempt)
		return {
			title,
			status: "did not run",
			duration: 0,
			attempts: 0,
			steps: [],
			failedStep: []
		};
	const outcome = test.outcome();
	const status =
		attempt.status === "passed" ? (outcome === "flaky" ? "flaky" : "passed") : attempt.status;
	const steps = stepData(attempt.steps, attempt.startTime.getTime(), { left: FLOW_BUDGET }, true);
	const error = attempt.error?.message ?? attempt.error?.value;
	return {
		title,
		status,
		duration: attempt.duration,
		attempts: test.results.length,
		steps,
		failedStep: failedStep(attempt.steps),
		error: error && stripVTControlCharacters(error).split("\n").slice(0, 200).join("\n"),
		trace: traceOf(attempt)
	};
};

interface Failure {
	test: TestCase;
	result: TestResult;
}

export default class FlowReporter implements Reporter {
	private html?: string;
	private suite?: Suite;
	private errors: string[] = [];
	private total = 0;
	private done = 0;
	private passed = 0;
	private flaky = 0;
	private interrupted = 0;
	private failures: Failure[] = [];
	private started = Date.now();

	constructor(options: { html?: string } = {}) {
		this.html = options.html;
	}

	printsToStdio() {
		return true;
	}

	onBegin(_config: unknown, suite: Suite) {
		const tests = suite.allTests();
		this.suite = suite;
		this.total = tests.length;
		this.started = Date.now();
		if (!process.argv.includes("--list")) return;
		for (const test of tests) console.log(`  ${specOf(test)} › ${titleOf(test)}`);
		console.log(
			`Total: ${tests.length} tests in ${suite.suites.flatMap((project) => project.suites).length} files`
		);
	}

	onStdOut(chunk: string | Buffer) {
		process.stdout.write(chunk);
	}

	onStdErr(chunk: string | Buffer) {
		process.stderr.write(chunk);
	}

	onTestEnd(test: TestCase, result: TestResult) {
		const retrying =
			result.status !== "passed" &&
			result.status !== "skipped" &&
			result.retry < test.retries;
		if (retrying) return;
		this.done++;
		const ok = result.status === "passed";
		if (result.status === "interrupted") this.interrupted++;
		else if (ok && result.retry > 0) this.flaky++;
		else if (ok) this.passed++;
		else this.failures.push({ test, result });
		const mark = ok ? green("✓") : result.status === "interrupted" ? dim("-") : red("✗");
		const counter = dim(`${this.done}/${this.total}`);
		console.log(
			`  ${mark} ${counter} ${specOf(test)} › ${titleOf(test)} ${dim(`(${seconds(result.duration)})`)}`
		);
	}

	onError(error: TestError) {
		const message = error.message ?? error.value ?? "error";
		this.errors.push(stripVTControlCharacters(message));
		console.log(red(message));
	}

	async onEnd() {
		if (process.argv.includes("--list")) return;
		for (const [index, { test, result: attempt }] of this.failures.entries()) {
			const step = failedStep(attempt.steps);
			const trace = traceOf(attempt);
			const message = (attempt.error?.message ?? attempt.status)
				.split("\n")
				.slice(0, 25)
				.join("\n");
			console.log(`\n${red(`${index + 1}) ${specOf(test)} › ${titleOf(test)}`)}`);
			if (step.length) console.log(`   at step: ${step.join(" › ")}`);
			console.log(message.replace(/^/gm, "   "));
			if (trace) console.log(dim(`   pnpm exec playwright show-trace ${trace}`));
		}
		const parts = [`${this.passed} passed`];
		if (this.flaky) parts.push(`${this.flaky} flaky`);
		if (this.failures.length) parts.push(red(`${this.failures.length} failed`));
		if (this.interrupted) parts.push(`${this.interrupted} interrupted`);
		if (this.done < this.total) parts.push(`${this.total - this.done} did not run`);
		console.log(`\n${parts.join(", ")} ${dim(`(${seconds(Date.now() - this.started)})`)}`);
		const report = this.html || process.env.E2E_REPORT_HAR ? this.report() : undefined;
		if (report && this.html) await writeHtmlReport(this.html, report);
		if (report && process.env.E2E_REPORT_HAR)
			await writeHar(process.env.E2E_REPORT_HAR, report);
	}

	private report(): ReportData {
		const specs = new Map<string, SpecData>();
		for (const test of this.suite?.allTests() ?? []) {
			const name = specOf(test);
			if (!specs.has(name)) specs.set(name, { name, flows: [] });
			specs.get(name)!.flows.push(flowData(test));
		}
		return {
			root,
			started: this.started,
			duration: Date.now() - this.started,
			specs: [...specs.values()],
			errors: this.errors
		};
	}
}
