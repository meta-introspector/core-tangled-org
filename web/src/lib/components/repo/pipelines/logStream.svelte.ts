import { subscribePipelineLogs } from "#lib/api/spindleLogs.ts";
import { createLogAccumulator, type LogStep } from "#lib/components/repo/pipelines/logs.ts";

export type LogStreamStatus = "connecting" | "streaming" | "done" | "dropped";

export interface LogStreamTarget {
	host: string;
	repo: string;
	pipeline: string;
	workflow: string;
	live: boolean;
	token?: () => Promise<string | undefined>;
}

// reconnects replay from line one, so keep retries short
const RETRY_DELAYS = [1_000, 2_000, 4_000];

// workflow live log subscription state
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
	#destroyed = false;

	constructor(target: LogStreamTarget) {
		this.#target = target;
	}

	open(): void {
		void this.#connect();
	}

	async #connect(): Promise<void> {
		const { host, repo, pipeline, workflow, live, token } = this.#target;
		let offered: string | undefined;
		try {
			offered = await token?.();
		} catch {
			this.status = "dropped";
			return;
		}
		if (this.#destroyed) return;
		this.#close = subscribePipelineLogs(
			host,
			repo,
			pipeline,
			[workflow],
			{
				onFrame: (frame) => {
					if (this.status === "connecting") this.status = "streaming";
					if (frame.kind === "error") {
						this.error = frame.message || frame.error;
						return;
					}
					const name =
						frame.kind === "control" ? frame.control.workflow : frame.data.workflow;
					if (name !== workflow) return;
					this.#attempt = 0;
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
			},
			offered
		);
	}

	destroy(): void {
		this.#destroyed = true;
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
			// clear accumulator before replay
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
		// trigger view update with fresh array reference
		this.steps = [...this.#accumulator.steps];
	}
}
