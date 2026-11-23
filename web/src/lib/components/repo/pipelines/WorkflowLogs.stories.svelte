<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import WorkflowLogs from "#lib/components/repo/pipelines/WorkflowLogs.svelte";
	import { viewportFrame } from "#lib/components/repo/pipelines/stories/frame.ts";
	import { isMac } from "#lib/components/ui/keyLabels.ts";
	import {
		cancelledWorkflowLog,
		failedWorkflowLog,
		longWorkflowLog,
		runningWorkflowLog,
		workflowLog
	} from "#fixtures/pipelines.ts";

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
		decorators: [viewportFrame()],
		args: {
			steps: workflowLog,
			status: "done" as const,
			workflowStatus: "success" as const
		}
	});
</script>

<script lang="ts">
	import { feed } from "#fixtures/logFeed.svelte.ts";
	import type { LogStep } from "#lib/components/repo/pipelines/logs.ts";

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
<Story name="Long" args={{ steps: longWorkflowLog }} />
<Story name="Live tail" args={{ status: "streaming", workflowStatus: "running" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={live.steps} />
	{/snippet}
</Story>
<Story name="Replayed tail" args={{ status: "streaming", workflowStatus: "success" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={replayed.steps} />
	{/snippet}
</Story>
<Story name="Bursting tail" args={{ status: "streaming", workflowStatus: "running" }}>
	{#snippet template(args)}
		<WorkflowLogs {...args} steps={burst.steps} />
	{/snippet}
</Story>
<Story name="Failed run" args={{ steps: failedWorkflowLog, workflowStatus: "failed" }} />
<Story name="Killed mid-step" args={{ steps: cancelledWorkflowLog, workflowStatus: "cancelled" }} />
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
<Story
	name="Find in logs"
	play={async ({ canvas, userEvent: user }) => {
		await expect(canvas.queryByRole("searchbox")).toBeNull();
		const mod = isMac() ? "Meta" : "Control";
		await user.keyboard(`{${mod}>}f{/${mod}}`);
		const input = await canvas.findByRole("searchbox", { name: "Find in logs" });
		await waitFor(() => expect(input).toHaveFocus());
		await user.type(input, "test.ts");
		await waitFor(() => expect(canvas.getAllByText("1/2")[0]).toBeVisible());
		await waitFor(() => expect(CSS.highlights.get("line-search")?.size).toBe(2));
		await user.clear(input);
		await user.type(input, "package-11");
		const install = () => canvas.getAllByRole("button", { name: /install dependencies/ })[0];
		await waitFor(() => expect(install()).toHaveAttribute("aria-expanded", "true"));
		await waitFor(() => expect(CSS.highlights.get("line-search-current")?.size).toBe(1));
		await user.keyboard("{Escape}");
		await waitFor(() => expect(canvas.queryByRole("searchbox")).toBeNull());
	}}
/>
