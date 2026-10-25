import type { PipelineSummary } from "#lib/components/repo/types.ts";
import { aggregateStatus, isLive } from "#lib/components/repo/pipelines/pipeline.ts";

const POLL_INTERVAL = 5_000;

interface Visibility {
	isHidden: () => boolean;
	subscribe: (listener: () => void) => () => void;
}

interface PollPipelineOptions {
	visibility?: Visibility;
}

const pageVisibility: Visibility = {
	isHidden: () => document.hidden,
	subscribe: (listener) => {
		document.addEventListener("visibilitychange", listener);
		return () => document.removeEventListener("visibilitychange", listener);
	}
};

const hasLivePipelines = (pipelines: PipelineSummary[]): boolean =>
	pipelines.some((pipeline) => {
		const status = aggregateStatus(pipeline);
		// approval starts the run without anything else changing on the page
		return status === "blocked" || isLive(status);
	});

export const pollPipelineCollection = (
	initial: PipelineSummary[],
	load: (current: PipelineSummary[], signal: AbortSignal) => Promise<PipelineSummary[]>,
	onUpdate: (pipelines: PipelineSummary[]) => void,
	options: PollPipelineOptions = {}
): (() => void) => {
	if (!hasLivePipelines(initial)) return () => {};

	const visibility = options.visibility ?? pageVisibility;
	let current = initial;
	let controller: AbortController | undefined;
	let timer: number | NodeJS.Timeout | undefined;
	let stopped = false;

	const stopTimer = () => {
		clearInterval(timer);
		timer = undefined;
	};

	const refresh = async () => {
		if (stopped || controller || visibility.isHidden()) return;
		controller = new AbortController();
		try {
			const updated = await load(current, controller.signal);
			if (!stopped) {
				current = updated;
				onUpdate(updated);
			}
		} catch {
			// keep the last good snapshot and try again while it still says live
		} finally {
			controller = undefined;
			if (!hasLivePipelines(current)) stopTimer();
		}
	};

	const startTimer = () => {
		if (timer || visibility.isHidden() || !hasLivePipelines(current)) return;
		timer = setInterval(() => void refresh(), POLL_INTERVAL);
	};

	const onVisibilityChange = () => {
		if (visibility.isHidden()) {
			stopTimer();
			controller?.abort();
			return;
		}
		void refresh();
		startTimer();
	};

	const unsubscribeVisibility = visibility.subscribe(onVisibilityChange);
	startTimer();

	return () => {
		stopped = true;
		stopTimer();
		controller?.abort();
		unsubscribeVisibility();
	};
};
