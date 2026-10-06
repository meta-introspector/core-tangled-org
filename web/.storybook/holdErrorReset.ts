export const holdErrorReset = () => {
	const original = window.setTimeout;
	window.setTimeout = ((handler: TimerHandler, delay?: number, ...rest: unknown[]) =>
		delay === 2000 ? 0 : original(handler, delay, ...rest)) as typeof window.setTimeout;
	return () => {
		window.setTimeout = original;
	};
};
