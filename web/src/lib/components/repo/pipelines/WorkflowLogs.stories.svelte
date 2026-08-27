<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import WorkflowLogs from "./WorkflowLogs.svelte";
	import {
		cancelledWorkflowLog,
		createLogTail,
		failedWorkflowLog,
		longWorkflowLog,
		runningWorkflowLog,
		workflowLog
	} from "$fixtures/pipelines";

	// the jump can only park a header at the top edge if there is log below it to
	// scroll through, so the last step carries a real tail
	const deepWorkflowLog = workflowLog.map((step, index) =>
		index === workflowLog.length - 1
			? {
					...step,
					lines: [
						...step.lines,
						...Array.from({ length: 120 }, (_, line) => `tail line ${line}`)
					]
				}
			: step
	);

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowLogs",
		component: WorkflowLogs,
		tags: ["autodocs"],
		args: {
			steps: workflowLog,
			status: "done" as const,
			workflowStatus: "success" as const
		}
	});
</script>

<script lang="ts">
	import type { LogStep } from "./logs";

	// the tail stories need a log that actually grows, because the whole point is
	// what the viewport does between two frames. one feed each, or whichever story
	// you open second starts on an exhausted tail
	const feed = (every = 250, frames = 1) => {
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

	// a flush has to land after the click, so the play function drives it rather than
	// a timer
	const drivenLog = (initial: LogStep[]) => {
		let steps = $state.raw<LogStep[]>(initial);
		const last = () => steps[steps.length - 1];
		return {
			get steps() {
				return steps;
			},
			flush: (line: string) => {
				steps = [...steps.slice(0, -1), { ...last(), lines: [...last().lines, line] }];
			},
			startStep: (name: string) => {
				const id = Math.max(...steps.map((step) => step.id)) + 1;
				steps = [...steps, { id, name, system: false, startedAt: Date.now(), lines: [] }];
			}
		};
	};

	const unfoldedByHand = drivenLog(runningWorkflowLog);
	const foldedByHand = drivenLog(runningWorkflowLog);

	// the rail drives the log through this, the way WorkflowView wires it
	let railJump: ((id: number) => void) | undefined;

	const landedOnTop = (element: Element | null) => {
		if (!(element instanceof HTMLElement)) return false;
		const scroller = element.closest(".overflow-y-auto");
		if (!scroller) return false;
		return (
			Math.abs(element.getBoundingClientRect().top - scroller.getBoundingClientRect().top) <=
			2
		);
	};

	const live = feed();
	const replayed = feed();
	// the app flushes once a frame, so a busy step lands several lines a tick
	const burst = feed(60, 2);
</script>

<Story name="Default" />
<!-- active step timer ticks while setup step stays folded -->
<Story
	name="Streaming"
	args={{ steps: runningWorkflowLog, status: "streaming", workflowStatus: "running" }}
/>
<!-- socket dropped mid-stream and attempting reconnect -->
<Story
	name="Reconnecting"
	args={{ steps: workflowLog, status: "connecting", workflowStatus: "running" }}
/>
<!-- no frames received yet -->
<Story name="Waiting" args={{ steps: [], status: "connecting", workflowStatus: "running" }} />
<!-- finished run with no output -->
<Story name="Empty" args={{ steps: [], status: "done" }} />
<Story name="Stream error" args={{ status: "done", error: "workflow not found" }} />
<!-- 4k lines virtualized -->
<Story name="Long" args={{ steps: longWorkflowLog }} />
<!-- a growing log on a live run: opens on the tail and keeps following it until
     you scroll or select, then hands the viewport over and offers the way back.
     the steps go through the template, because args are a snapshot: storybook
     reads them once per story and never sees the feed move -->
<Story name="Live tail" args={{ status: "streaming", workflowStatus: "running" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={live.steps} />
	{/snippet}
</Story>
<!-- the same growing log on a finished run: opens at the first step and stays put -->
<Story name="Replayed tail" args={{ status: "streaming", workflowStatus: "success" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={replayed.steps} />
	{/snippet}
</Story>
<!-- lines landing every frame, the way a busy step really arrives: scrolling away
     still has to take the viewport on the first try -->
<Story name="Bursting tail" args={{ status: "streaming", workflowStatus: "running" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={burst.steps} />
	{/snippet}
</Story>
<!-- the run died on its last step: the failure stays open with everything above it
     folded, and the cross carries the outcome -->
<Story name="Failed run" args={{ steps: failedWorkflowLog, workflowStatus: "failed" }} />
<!-- killed mid-step, so the last step has a start and no end: its timer shows the
     time it reached instead of counting up forever -->
<Story name="Killed mid-step" args={{ steps: cancelledWorkflowLog, workflowStatus: "cancelled" }} />
<!-- the rail's jump has to open the step, not land the reader on a closed header -->
<Story
	name="Jump to a folded step"
	args={{ steps: deepWorkflowLog }}
	play={async ({ canvas }) => {
		const header = () => canvas.getAllByRole("button", { name: /install dependencies/ })[0];
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "false"));
		await waitFor(() => expect(railJump).toBeTruthy());
		railJump?.(1);
		await waitFor(() =>
			expect(canvas.getByText("pnpm install --frozen-lockfile")).toBeVisible()
		);
		await waitFor(() => {
			expect(document.activeElement?.textContent).toContain("install dependencies");
			expect(landedOnTop(document.activeElement)).toBe(true);
		});
	}}
>
	{#snippet template(args)}
		<WorkflowLogs {...args} onready={(jump) => (railJump = jump)} />
	{/snippet}
</Story>
<!-- a step opened by hand stays open through the next flush -->
<Story
	name="Opened by hand"
	args={{ status: "streaming", workflowStatus: "running" }}
	play={async ({ canvas }) => {
		const header = () =>
			canvas.getAllByRole("button", { name: /Clone repository into workspace/ })[0];
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "false"));
		await userEvent.click(header());
		await waitFor(() => expect(canvas.getByText("git init")).toBeVisible());
		unfoldedByHand.flush("one more line");
		await waitFor(() => expect(canvas.getByText("one more line")).toBeVisible());
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "true"));
		expect(canvas.getByText("git init")).toBeVisible();
	}}
>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={unfoldedByHand.steps} />
	{/snippet}
</Story>
<!-- and a step closed by hand stays closed, even once the run folds it by itself -->
<Story
	name="Closed by hand"
	args={{ status: "streaming", workflowStatus: "running" }}
	play={async ({ canvas }) => {
		const header = () => canvas.getAllByRole("button", { name: /run tests/ })[0];
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "true"));
		await userEvent.click(header());
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "false"));
		foldedByHand.startStep("build the site");
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /build the site/ })).toBeVisible()
		);
		await waitFor(() => expect(header()).toHaveAttribute("aria-expanded", "false"));
		expect(canvas.queryByText(/format.test.ts/)).toBeNull();
	}}
>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={foldedByHand.steps} />
	{/snippet}
</Story>
