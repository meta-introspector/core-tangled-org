import { subscribePipelineLogs } from "$lib/api/spindleLogs";
import { createLogAccumulator, type LogStep } from "./logs";

export type LogStreamStatus = "connecting" | "streaming" | "done" | "dropped";

export interface LogStreamTarget {
	host: string;
	pipeline: string;
	workflow: string;
	live: boolean;
}

// a reconnect replays the log from line one, so keep the retry delays short
const RETRY_DELAYS = [1_000, 2_000, 4_000];

// holds the state of a live log subscription for one workflow
export class LogStream {
	steps = $state.raw<LogStep[]>([]);
	status = $state<LogStreamStatus>("connecting");
	error = $state<string | null>(null);

	readonly #target: LogStreamTarget;
	#accumulator = createLogAccumulator();
	#close: (() => void) | null = null;
	#flush: number | undefined;
	#retry: number | undefined;
	#attempt = 0;
	#dirty = false;

	constructor(target: LogStreamTarget) {
		this.#target = target;
	}

	open(): void {
		const { host, pipeline, workflow, live } = this.#target;
		this.#close = subscribePipelineLogs(host, pipeline, [workflow], {
			onFrame: (frame) => {
				if (this.status === "connecting") this.status = "streaming";
				if (frame.kind === "error") {
					this.error = frame.message || frame.error;
					return;
				}
				// ignore frames for other workflows
				const name =
					frame.kind === "control" ? frame.control.workflow : frame.data.workflow;
				if (name !== workflow) return;
				this.#dirty = this.#accumulator.push(frame) || this.#dirty;
				this.#schedule();
			},
			onClose: (clean) => {
				this.#close = null;
				this.#render();
				if (clean || !live || this.#attempt >= RETRY_DELAYS.length) {
					this.status = clean || !live ? "done" : "dropped";
					return;
				}
				this.#reconnect();
			}
		});
	}

	destroy(): void {
		this.#close?.();
		this.#close = null;
		clearTimeout(this.#retry);
		if (this.#flush !== undefined) {
			cancelAnimationFrame(this.#flush);
			this.#flush = undefined;
		}
	}

	#reconnect(): void {
		const delay = RETRY_DELAYS[this.#attempt];
		this.#attempt += 1;
		this.status = "connecting";
		this.#retry = window.setTimeout(() => {
			this.#retry = undefined;
			// start a new accumulator before the replay
			this.#accumulator = createLogAccumulator();
			this.steps = [];
			this.open();
		}, delay);
	}

	#schedule(): void {
		if (this.#flush !== undefined) return;
		this.#flush = requestAnimationFrame(() => {
			this.#flush = undefined;
			this.#render();
		});
	}

	#render(): void {
		if (!this.#dirty) return;
		this.#dirty = false;
		// this causes a view update by giving svelte a new array reference
		this.steps = [...this.#accumulator.steps];
	}
}
