import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
	subscribePipelineLogs,
	type LogFrame,
	type LogStreamHandlers
} from "#lib/api/spindleLogs.ts";
import { LogStream } from "#lib/components/repo/pipelines/logStream.svelte.ts";

vi.mock("#lib/api/spindleLogs.ts", () => ({ subscribePipelineLogs: vi.fn() }));

const mockedSubscribe = vi.mocked(subscribePipelineLogs);

const time = "2026-01-01T00:00:00Z";

const line = (content: string, workflow = "build"): LogFrame => ({
	kind: "data",
	data: { time, workflow, step: 0, content: `${content}\n`, stream: "stdout" }
});

const start: LogFrame = {
	kind: "control",
	control: { time, workflow: "build", step: 0, content: "run", status: "start" }
};

const contents = (stream: LogStream) => stream.steps.flatMap((step) => step.lines);

describe("LogStream", () => {
	let connections: LogStreamHandlers[];
	let settled: boolean;

	const connect = () => {
		const stream = new LogStream({
			host: "spindle.example",
			repo: "did:plc:repo",
			pipeline: "p1",
			workflow: "build",
			settled: () => settled
		});
		stream.open();
		return stream;
	};

	const deliver = (frames: LogFrame[]) => {
		const handlers = connections[connections.length - 1];
		for (const frame of frames) handlers.onFrame(frame);
	};

	const close = (code = 1006) => connections[connections.length - 1].onClose?.(code);

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["setTimeout", "requestAnimationFrame"] });
		connections = [];
		settled = false;
		mockedSubscribe.mockImplementation((_host, _repo, _pipeline, _workflows, handlers) => {
			connections.push(handlers);
			return () => {};
		});
	});

	afterEach(() => {
		vi.useRealTimers();
		mockedSubscribe.mockReset();
	});

	it("resumes after a drop without losing or repeating lines", () => {
		const stream = connect();
		deliver([start, line("one"), line("two")]);
		close();
		expect(stream.status).toBe("connecting");
		expect(contents(stream)).toEqual(["one", "two"]);

		vi.advanceTimersByTime(1_000);
		expect(connections).toHaveLength(2);
		deliver([start, line("one")]);
		expect(stream.status).toBe("connecting");
		deliver([line("two"), line("three")]);
		vi.advanceTimersToNextFrame();
		expect(stream.status).toBe("streaming");
		expect(contents(stream)).toEqual(["one", "two", "three"]);
	});

	it("skips frames for other workflows when counting the replay", () => {
		const stream = connect();
		deliver([start, line("one", "test"), line("one")]);
		close();
		vi.advanceTimersByTime(1_000);
		deliver([line("one", "test"), start, line("one"), line("two")]);
		close(1000);
		expect(contents(stream)).toEqual(["one", "two"]);
	});

	it("reconnects when a proxy goes away cleanly mid-run", () => {
		const stream = connect();
		deliver([start, line("one")]);
		close(1001);
		expect(stream.status).toBe("connecting");
		vi.advanceTimersByTime(1_000);
		deliver([start, line("one"), line("two")]);
		vi.advanceTimersToNextFrame();
		expect(contents(stream)).toEqual(["one", "two"]);
	});

	it("ends once a settled run closes", () => {
		const stream = connect();
		deliver([start, line("one")]);
		settled = true;
		close();
		expect(stream.status).toBe("done");
		expect(connections).toHaveLength(1);
	});

	it("reconnects when a reconnect replays everything and has nothing new", () => {
		const stream = connect();
		deliver([start, line("one")]);
		close();
		vi.advanceTimersByTime(1_000);
		deliver([start, line("one")]);
		close();
		expect(stream.status).toBe("connecting");
		vi.advanceTimersByTime(2_000);
		expect(connections).toHaveLength(3);
		deliver([start, line("one"), line("two")]);
		vi.advanceTimersToNextFrame();
		expect(stream.status).toBe("streaming");
		expect(contents(stream)).toEqual(["one", "two"]);
	});

	it("drops after the retries run out without progress", () => {
		const stream = connect();
		close();
		for (const delay of [1_000, 2_000, 4_000]) {
			vi.advanceTimersByTime(delay);
			close();
		}
		expect(connections).toHaveLength(4);
		expect(stream.status).toBe("dropped");
	});

	it("restarts the retry budget once lines flow again", () => {
		const stream = connect();
		deliver([start]);
		close();
		vi.advanceTimersByTime(1_000);
		close();
		vi.advanceTimersByTime(2_000);
		deliver([start, line("one")]);
		close();
		for (const delay of [1_000, 2_000]) {
			vi.advanceTimersByTime(delay);
			close();
		}
		expect(stream.status).toBe("connecting");
	});
});
