<script module lang="ts">
	import { tv } from "tailwind-variants";
	import type { LogRow } from "./logs";

	export const workflowLogs = tv({
		slots: {
			viewport: "overflow-y-auto rounded typography-monospace-regular",
			sizer: "relative w-full",
			row: "absolute top-0 left-0 flex w-full",
			header: "sticky top-0 z-10 flex w-full cursor-pointer items-center gap-2 rounded-t border-x border-t border-border-default bg-background-default px-3 text-left font-sans typography-paragraph-regular",
			chevron: "size-4 shrink-0 text-foreground-muted",
			name: "truncate font-semibold text-foreground-default",
			elapsed: "ml-auto shrink-0 text-foreground-muted tabular-nums",
			body: "w-full min-w-0 border-x border-border-default bg-background-default px-3",
			command: "break-all whitespace-pre-wrap text-foreground-info",
			line: "break-all whitespace-pre-wrap text-foreground-default",
			empty: "flex items-center justify-center gap-2 rounded border border-border-default bg-background-default p-12 text-base text-foreground-muted italic",
			status: "flex items-center gap-2 px-1 py-2 text-foreground-muted"
		},
		variants: {
			// closed step rounds both ends
			collapsed: { true: { header: "rounded-b border-b" }, false: { header: "border-b" } },
			first: { true: { body: "pt-1.5" }, false: {} },
			// last row rounds bottom corners
			last: { true: { body: "rounded-b border-b pb-1.5" }, false: {} }
		}
	});

	// initial row heights, measurement corrects wrapped lines after mount
	const ROW_HEIGHT: Record<LogRow["kind"], number> = {
		step: 44,
		command: 22,
		line: 22,
		gap: 8
	};

	// slack for a fractional scrollTop. it has to stay under one line, or a single
	// appended line still reads as "at the end" and the tail creeps along after the
	// reader took over
	const END_SLACK = 8;

	// a scroll event lands a frame or two after the virtualizer sets scrollTop, so
	// anything inside this window is ours and never counts as the reader scrolling
	const COMMAND_WINDOW = 120;
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { SvelteSet } from "svelte/reactivity";
	import {
		createVirtualizer,
		defaultRangeExtractor,
		elementScroll,
		type SvelteVirtualizer,
		type VirtualizerOptions
	} from "@tanstack/svelte-virtual";
	import ArrowDownToLine from "$icon/arrow-down-to-line";
	import ChevronDown from "$icon/chevron-down";
	import ChevronRight from "$icon/chevron-right";
	import TriangleAlert from "$icon/triangle-alert";
	import Button from "$lib/components/ui/Button.svelte";
	import Error from "$lib/components/ui/Error.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Elapsed from "./Elapsed.svelte";
	import { isLastRow, rowKey, toRows, type LogStep } from "./logs";
	import type { LogStreamStatus } from "./logStream.svelte";

	interface Props {
		steps: LogStep[];
		status: LogStreamStatus;
		// the run is still going, so the tail is worth following
		live?: boolean;
		// stream error frame if spindle sent one
		error?: string | null;
	}

	let { steps, status, live = false, error = null }: Props = $props();

	let viewport = $state<HTMLDivElement | null>(null);
	let scrollTop = $state(0);
	// the reader scrolled away from the tail and owns the viewport until they come back
	let detached = $state(false);
	// a selection in flight, so new lines must not pull the text out from under it
	let selecting = $state(false);
	let commandedAt = 0;
	let openedAtTail = false;
	// explicitly toggled step ids
	const toggled = new SvelteSet<number>();

	const following = $derived(live && !detached && !selecting);

	const collapsed = $derived(
		new Set(
			steps
				.filter((step) => (toggled.has(step.id) ? !step.system : step.system))
				.map((step) => step.id)
		)
	);
	const rows = $derived(toRows(steps, collapsed));
	const rangeExtractor = (range: Parameters<typeof defaultRangeExtractor>[0]) => {
		const indexes = defaultRangeExtractor(range);
		let activeHeader = -1;
		for (let i = Math.min(range.startIndex, rows.length - 1); i >= 0; i--) {
			if (rows[i]?.kind === "step") {
				activeHeader = i;
				break;
			}
		}
		if (activeHeader !== -1 && !indexes.includes(activeHeader)) {
			indexes.unshift(activeHeader);
		}
		return indexes;
	};

	// every scroll the virtualizer performs comes through here, which is how the
	// scroll handler tells our own scrolling apart from the reader's
	const scrollToFn: VirtualizerOptions<HTMLDivElement, HTMLElement>["scrollToFn"] = (
		offset,
		options,
		instance
	) => {
		commandedAt = performance.now();
		elementScroll(offset, options, instance);
	};

	const virtualizer = createVirtualizer<HTMLDivElement, HTMLElement>({
		count: 0,
		getScrollElement: () => viewport,
		estimateSize: () => ROW_HEIGHT.line,
		measureElement: (element) => Math.round(element.getBoundingClientRect().height),
		overscan: 24,
		rangeExtractor,
		scrollToFn,
		// hold the bottom edge still while rows land and remeasure, instead of
		// letting a corrected estimate shift the text under the reader
		anchorTo: "end",
		scrollEndThreshold: END_SLACK,
		followOnAppend: false
	});

	$effect.pre(() => {
		const current = rows;
		const scroller = viewport;
		const follow = following;
		untrack(() =>
			$virtualizer.setOptions({
				count: current.length,
				getScrollElement: () => scroller,
				estimateSize: (index) =>
					current[index] ? ROW_HEIGHT[current[index].kind] : ROW_HEIGHT.line,
				getItemKey: (index) => (current[index] ? rowKey(current[index], index) : index),
				rangeExtractor,
				// the virtualizer only follows when the viewport already sat at the end,
				// so a reader who scrolled up keeps their place
				followOnAppend: follow
			})
		);
	});

	// a live run opens on its tail. a finished one opens at the first step, the way
	// you read a log you already know the end of
	$effect(() => {
		const instance = $virtualizer;
		if (openedAtTail || !live || !viewport || rows.length === 0) return;
		openedAtTail = true;
		instance.scrollToEnd();
	});

	const onscroll = () => {
		const scroller = viewport;
		if (!scroller) return;
		scrollTop = scroller.scrollTop;
		const distance = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
		// back at the end, whoever put us there: follow the tail again
		if (distance <= END_SLACK) {
			detached = false;
			return;
		}
		if (performance.now() - commandedAt < COMMAND_WINDOW) return;
		detached = true;
	};

	const onselectionchange = () => {
		const scroller = viewport;
		const selection = document.getSelection();
		if (!scroller) return;
		selecting =
			selection !== null &&
			!selection.isCollapsed &&
			selection.anchorNode !== null &&
			scroller.contains(selection.anchorNode);
	};

	const jumpToTail = () => {
		detached = false;
		$virtualizer.scrollToEnd();
	};

	const stickyInfo = $derived.by(() => {
		if (scrollTop <= 0) return null;
		const virtualItems = $virtualizer.getVirtualItems();
		let activeStep: { step: LogStep; index: number; start: number } | null = null;
		let nextStepStart: number | null = null;

		for (const item of virtualItems) {
			const row = rows[item.index];
			if (row?.kind === "step") {
				if (item.start <= scrollTop) {
					activeStep = { step: row.step, index: item.index, start: item.start };
				} else if (activeStep && nextStepStart === null) {
					nextStepStart = item.start;
					break;
				}
			}
		}

		if (!activeStep) return null;
		const offset =
			nextStepStart !== null ? Math.min(0, nextStepStart - ROW_HEIGHT.step - scrollTop) : 0;
		return { ...activeStep, offset };
	});
	type LogVirtualizer = SvelteVirtualizer<HTMLDivElement, HTMLElement>;

	const measure = (node: HTMLElement, instance: LogVirtualizer) => {
		instance.measureElement(node);
		return { update: (next: LogVirtualizer) => next.measureElement(node) };
	};

	const toggle = (id: number) => {
		if (toggled.has(id)) toggled.delete(id);
		else toggled.add(id);
	};

	const classes = workflowLogs;
</script>

<svelte:document {onselectionchange} />

{#if steps.length === 0}
	<div class={classes().empty()}>
		{#if status === "connecting"}
			<Spinner class="size-4" /> Waiting for the spindle
		{:else}
			<TriangleAlert class="size-4" aria-hidden="true" /> No logs for this workflow
		{/if}
	</div>
{:else}
	<div class="relative">
		<div
			bind:this={viewport}
			{onscroll}
			class={classes().viewport()}
			style="height: min(70dvh, 60rem)"
		>
			{#if stickyInfo}
				{@const slots = classes({
					collapsed: collapsed.has(stickyInfo.step.id),
					first: rows[stickyInfo.index - 1]?.kind === "step",
					last: isLastRow(rows, stickyInfo.index)
				})}
				<div
					class="pointer-events-auto sticky top-0 z-20 -mb-11 w-full"
					style="transform: translateY({stickyInfo.offset}px)"
				>
					<button
						type="button"
						class={slots.header()}
						style="min-height: {ROW_HEIGHT.step}px"
						aria-expanded={!collapsed.has(stickyInfo.step.id)}
						onclick={() => toggle(stickyInfo.step.id)}
					>
						{#if collapsed.has(stickyInfo.step.id)}
							<ChevronRight class={slots.chevron()} aria-hidden="true" />
						{:else}
							<ChevronDown class={slots.chevron()} aria-hidden="true" />
						{/if}
						<span class={slots.name()}>{stickyInfo.step.name}</span>
						<Elapsed
							start={stickyInfo.step.startedAt}
							end={stickyInfo.step.finishedAt}
							class={slots.elapsed()}
						/>
					</button>
				</div>
			{/if}
			<div class={classes().sizer()} style="height: {$virtualizer.getTotalSize()}px">
				{#each $virtualizer.getVirtualItems() as item (item.key)}
					{@const row = rows[item.index]}
					{#if row}
						{@const slots = classes({
							collapsed: row.kind === "step" && collapsed.has(row.step.id),
							first: rows[item.index - 1]?.kind === "step",
							last: isLastRow(rows, item.index)
						})}
						<div
							class={slots.row()}
							style="transform: translateY({item.start}px)"
							data-index={item.index}
							use:measure={$virtualizer}
						>
							{#if row.kind === "step"}
								<button
									type="button"
									class="{slots.header()} pointer-events-auto"
									style="position: sticky; top: 0; min-height: {ROW_HEIGHT.step}px"
									aria-expanded={!collapsed.has(row.step.id)}
									onclick={() => toggle(row.step.id)}
								>
									{#if collapsed.has(row.step.id)}
										<ChevronRight class={slots.chevron()} aria-hidden="true" />
									{:else}
										<ChevronDown class={slots.chevron()} aria-hidden="true" />
									{/if}
									<span class={slots.name()}>{row.step.name}</span>
									<Elapsed
										start={row.step.startedAt}
										end={row.step.finishedAt}
										class={slots.elapsed()}
									/>
								</button>
							{:else if row.kind === "command"}
								<div class={slots.body()}>
									<div class={slots.command()}>{row.command}</div>
								</div>
							{:else if row.kind === "line"}
								<div class={slots.body()}>
									<!-- ansi_up escapes the log text; the only markup is its own spans -->
									<div class={slots.line()}>{@html row.html}</div>
								</div>
							{:else if row.kind === "gap"}
								<div style="height: {ROW_HEIGHT.gap}px" class="w-full"></div>
							{/if}
						</div>
					{/if}
				{/each}
			</div>
		</div>
		{#if live && detached}
			<div class="pointer-events-none absolute inset-x-0 bottom-3 flex justify-center">
				<Button
					size="small"
					icon={ArrowDownToLine}
					class="pointer-events-auto shadow-regular"
					onclick={jumpToTail}
				>
					Jump to latest
				</Button>
			</div>
		{/if}
	</div>
{/if}

{#if error}
	<Error label={error} class="mt-2" />
{:else if status === "connecting" && steps.length > 0}
	<div class={classes().status()}><Spinner class="size-4" /> Reconnecting to the spindle</div>
{/if}
