<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { WorkflowSummary } from "#lib/components/repo/types.ts";
	import WorkflowView from "#lib/components/repo/pipelines/WorkflowView.svelte";
	import { viewportFrame } from "#lib/components/repo/pipelines/stories/frame.ts";
	import {
		cancelledWorkflowLog,
		failedWorkflowLog,
		longWorkflowLog,
		pipelines,
		runningWorkflowLog,
		workflowLog,
		worstCasePipelines
	} from "#fixtures/pipelines.ts";
	import PipelineRetryButton from "#lib/components/repo/pipelines/PipelineRetryButton.svelte";

	const [running, mixed, passed] = pipelines;
	const killed = pipelines[5];

	// the spindle rejected this one before it could produce output, so the banner
	// carries the whole story and the log pane stays empty
	const refused: WorkflowSummary = {
		name: "deploy",
		status: "failed",
		duration: 0,
		error: 'spindle refused the workflow\nunknown engine "nixery"\nsupported engines: docker, microvm\nsee docs.tangled.org/spindles/workflows/'
	};
	const refusedRun = { ...mixed, workflows: [...mixed.workflows, refused] };

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowView",
		component: WorkflowView,
		tags: ["autodocs"],
		decorators: [viewportFrame()],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			pipeline: passed,
			workflow: passed.workflows[0],
			steps: workflowLog,
			status: "done" as const
		}
	});
</script>

<script lang="ts">
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import { feed } from "#fixtures/logFeed.svelte.ts";

	const live = feed();

	// the two last steps carry wrapped lines, so rows the log has never painted sit far
	// from where their single-line estimate puts them
	const stretched = workflowLog.map((step, index) =>
		index >= 2
			? {
					...step,
					lines: [
						...step.lines,
						...Array.from({ length: 40 }, (_, n) => `${n} ${"x".repeat(360)}`)
					]
				}
			: step
	);

	// how far a line sits below the top of the log scroller
	const distanceFromTop = (line: HTMLElement) => {
		const scroller = line.closest(".overflow-y-auto");
		if (!scroller) throw new Error("the line is not inside the log scroller");
		const pad = parseFloat(getComputedStyle(scroller).paddingTop) || 0;
		return line.getBoundingClientRect().top - scroller.getBoundingClientRect().top - pad;
	};

	// what the log paints at the very top of the pane, sticky copy included
	const topRow = (line: HTMLElement) => {
		const scroller = line.closest(".overflow-y-auto");
		if (!scroller) throw new Error("the line is not inside the log scroller");
		const rect = scroller.getBoundingClientRect();
		const painted = document.elementFromPoint(rect.left + rect.width / 2, rect.top + 6);
		return (painted?.textContent ?? "").trim();
	};

	// a live run whose frames the story pushes by hand
	const driven = (initial: typeof workflowLog) => {
		let steps = $state.raw(initial);
		return {
			get steps() {
				return steps;
			},
			flush(line: string) {
				const last = steps[steps.length - 1];
				steps = [...steps.slice(0, -1), { ...last, lines: [...last.lines, line] }];
			}
		};
	};

	const streaming = driven(stretched);
</script>

<Story name="Default" />
<Story
	name="Streaming"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		steps: runningWorkflowLog,
		status: "streaming"
	}}
/>
<Story
	name="Failed workflow"
	args={{ pipeline: mixed, workflow: mixed.workflows[1], steps: failedWorkflowLog }}
/>
<!-- multi-line error, and no logs to show for it -->
<Story
	name="Workflow error details"
	args={{ pipeline: refusedRun, workflow: refused, steps: [] }}
/>
<Story
	name="Cancelled"
	args={{ pipeline: killed, workflow: killed.workflows[0], steps: cancelledWorkflowLog }}
/>
<Story name="Long log" args={{ steps: longWorkflowLog }} />
<!-- connected, no frames yet -->
<Story
	name="Waiting"
	args={{ pipeline: running, workflow: running.workflows[2], steps: [], status: "connecting" }}
/>
<!-- socket dropped mid-stream -->
<Story name="Reconnecting" args={{ status: "connecting" }} />
<Story name="Stream error" args={{ steps: [], error: "workflow not found" }} />
<Story
	name="Live tail"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		status: "streaming" as const
	}}
>
	{#snippet template(args)}
		<WorkflowView {...args} steps={live.steps} />
	{/snippet}
</Story>

<Story
	name="Jump from the step rail"
	args={{ steps: stretched, status: "done" }}
	play={async ({ canvas }) => {
		await userEvent.click(await canvas.findByRole("button", { name: /build/ }));
		const rail = await canvas.findByRole("list", { name: "Workflow steps" });
		await userEvent.click(within(rail).getByRole("button", { name: /install dependencies/ }));
		await waitFor(() => {
			// the step opens and its first line lands at the top of the log
			expect(
				distanceFromTop(canvas.getByText("pnpm install --frozen-lockfile"))
			).toBeLessThan(80);
		});
	}}
/>

<Story
	name="Jump to a step far below"
	args={{ steps: stretched, status: "done" }}
	play={async ({ canvas }) => {
		await userEvent.click(await canvas.findByRole("button", { name: /build/ }));
		const rail = await canvas.findByRole("list", { name: "Workflow steps" });
		await userEvent.click(within(rail).getByRole("button", { name: /run tests/ }));
		await waitFor(() => {
			expect(distanceFromTop(canvas.getByText("pnpm test"))).toBeLessThan(80);
		});
		expect(topRow(canvas.getByText("pnpm test"))).toContain("run tests");
	}}
/>

<Story
	name="Jump while the log streams"
	args={{
		pipeline: running,
		workflow: running.workflows[1],
		steps: streaming.steps,
		status: "streaming"
	}}
	play={async ({ canvas }) => {
		const rail = await canvas.findByRole("list", { name: "Workflow steps" });
		await userEvent.click(within(rail).getByRole("button", { name: /install dependencies/ }));
		await waitFor(() => {
			expect(
				distanceFromTop(canvas.getByText("pnpm install --frozen-lockfile"))
			).toBeLessThan(80);
		});
		streaming.flush("one more line");
		await waitFor(() => {
			expect(
				distanceFromTop(canvas.getByText("pnpm install --frozen-lockfile"))
			).toBeLessThan(80);
		});
	}}
/>

<Story
	name="Worst case: fork pull request"
	args={{
		pipeline: worstCasePipelines.forkPull,
		workflow: worstCasePipelines.forkPull.workflows[0],
		steps: failedWorkflowLog
	}}
>
	{#snippet template(args)}
		<WorkflowView {...args}>
			{#snippet actions()}
				<PipelineRetryButton workflowName={args.workflow.name} retry={async () => {}} />
			{/snippet}
		</WorkflowView>
	{/snippet}
</Story>
<Story
	name="Worst case: long branch push"
	args={{
		pipeline: worstCasePipelines.longPush,
		workflow: worstCasePipelines.longPush.workflows[0],
		steps: runningWorkflowLog,
		status: "streaming"
	}}
/>
<Story
	name="Worst case: one manual workflow"
	args={{
		pipeline: worstCasePipelines.oneManual,
		workflow: worstCasePipelines.oneManual.workflows[0]
	}}
/>
