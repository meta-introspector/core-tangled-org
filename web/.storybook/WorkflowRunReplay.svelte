<script lang="ts">
	// story-only driver: ticks a scripted run frame by frame, the way the log stream
	// feeds the real page, so the rail's step animations can actually be seen.
	// remounting a story restarts the run, and the button replays it without a reload
	import type { Snippet } from "svelte";
	import type { LogStep } from "#lib/components/repo/pipelines/logs.ts";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";

	// what $fixtures/pipelines' createWorkflowRun hands back — the fixture itself stays
	// on the story's side of the fence
	interface Replay {
		advance: () => LogStep[];
		exhausted: () => boolean;
		status: () => PipelineStatus;
	}

	interface Props {
		/** a fresh run, called again on every replay */
		create: () => Replay;
		/** frames replayed before the first paint, for joining a run already in flight */
		from?: number;
		/** ms between frames */
		interval?: number;
		children: Snippet<[{ steps: LogStep[]; status: PipelineStatus }]>;
	}

	let { create, from = 0, interval = 320, children }: Props = $props();

	let attempt = $state(0);
	let steps = $state.raw<LogStep[]>([]);
	let status = $state<PipelineStatus>("running");

	$effect(() => {
		void attempt;
		const run = create();
		for (let i = 0; i < from; i++) run.advance();
		steps = run.advance();
		status = run.status();
		const timer = setInterval(() => {
			steps = run.advance();
			status = run.status();
			if (run.exhausted()) clearInterval(timer);
		}, interval);
		return () => clearInterval(timer);
	});
</script>

<div class="flex flex-col gap-sm font-sans typography-paragraph-regular">
	{@render children({ steps, status })}
	<div class="flex items-center gap-xs text-foreground-muted">
		<span>{status}</span>
		<button
			type="button"
			class="cursor-pointer rounded-sm border border-border-default px-xs py-2xs text-foreground-default"
			onclick={() => (attempt += 1)}
		>
			Replay
		</button>
	</div>
</div>
