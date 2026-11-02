import { createLogTail } from "./pipelines.ts";
import type { LogStep } from "#lib/components/repo/pipelines/logs.ts";

export const feed = (every = 250, frames = 1) => {
	const tail = createLogTail();
	let steps = $state<LogStep[]>(tail.advance());
	$effect(() => {
		const timer = setInterval(() => {
			let next = steps;
			for (let i = 0; i < frames; i++) next = tail.advance();
			steps = next;
			if (tail.exhausted()) clearInterval(timer);
		}, every);
		return () => clearInterval(timer);
	});
	return {
		get steps() {
			return steps;
		}
	};
};
