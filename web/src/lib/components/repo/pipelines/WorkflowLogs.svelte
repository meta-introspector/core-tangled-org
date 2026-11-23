<script module lang="ts">
	import { tv } from "tailwind-variants";
	import type { LogRow } from "#lib/components/repo/pipelines/logs.ts";

	export const workflowLogs = tv({
		slots: {
			viewport: "min-h-0 flex-1 typography-monospace-regular [overflow-anchor:none]",
			sizer: "relative w-full",
			row: "absolute top-0 left-0 flex w-full",
			header: "sticky top-0 z-10 flex w-full cursor-pointer items-center gap-xs rounded-t-md border-x border-t border-border-default bg-background-default px-sm text-left font-sans typography-paragraph-regular",
			chevron: "size-3.5 shrink-0 text-foreground-muted",
			name: "truncate text-foreground-default",
			elapsed: "ml-auto shrink-0 text-foreground-subtle tabular-nums",
			body: "w-full min-w-0 border-x border-border-default bg-background-default px-sm",
			command: "break-all whitespace-pre-wrap text-foreground-info",
			line: "break-all whitespace-pre-wrap text-foreground-default",
			empty: "flex min-h-0 grow items-center justify-center gap-xs p-4xl typography-paragraph-large text-foreground-muted italic",
			status: "flex items-center gap-xs px-2xs py-xs text-foreground-muted"
		},
		variants: {
			// only the headers still below the pinned copy ride over it, so an arriving
			// card covers the one on its way out while the copy keeps the edge for itself
			incoming: { true: { row: "z-30" }, false: {} },
			paged: {
				true: { viewport: "overflow-y-hidden" },
				false: { viewport: "scrollbar-gutter-stable overflow-y-auto" }
			},
			// closed step rounds both ends
			collapsed: { true: { header: "rounded-b-md border-b" }, false: { header: "border-b" } },
			// the room under a step header matches the room over the next one: the body's
			// top padding adds up to the same distance as its bottom padding and the gap
			first: { true: { body: "pt-sm" }, false: {} },
			// last row rounds the bottom corners and leaves the gap's share of room
			last: { true: { body: "rounded-b-md border-b pb-2xs" }, false: {} },
			stepStatus: {
				pending: { name: "text-foreground-muted" },
				active: { name: "font-medium" },
				done: { name: "text-foreground-default" },
				error: { name: "font-medium text-foreground-danger" }
			}
		}
	});

	type HeaderSlots = ReturnType<typeof workflowLogs>;

	// initial row heights, measurement corrects wrapped lines after mount
	const ROW_HEIGHT: Record<LogRow["kind"], number> = {
		step: remToPx(2.75),
		command: remToPx(1.375),
		line: remToPx(1.375),
		gap: remToPx(0.5)
	};

	const END_SLACK = 8;

	const END_PADDING = remToPx(0.5);

	const NEAR_END = 70;

	const distanceFromEnd = (scroller: HTMLElement): number =>
		scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
</script>

<script lang="ts">
	import { tick, untrack } from "svelte";
	import { on } from "svelte/events";
	import { followPage } from "#lib/pageDock.svelte.ts";
	import { SvelteMap, SvelteSet } from "svelte/reactivity";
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
	import { remToPx } from "#lib/rem.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import ShimmerText from "#lib/components/ui/ShimmerText.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";
	import Elapsed from "#lib/components/repo/pipelines/Elapsed.svelte";
	import StepStatusIcon from "#lib/components/repo/pipelines/StepStatusIcon.svelte";
	import {
		htmlText,
		isLastRow,
		rowKey,
		stepStatuses,
		toRows,
		type LogStep,
		type StepStatus
	} from "#lib/components/repo/pipelines/logs.ts";
	import { isLive } from "#lib/components/repo/pipelines/pipeline.ts";
	import type { LogStreamStatus } from "#lib/components/repo/pipelines/logStream.svelte.ts";
	import LineSearch from "#lib/components/lines/LineSearch.svelte";
	import { Finder } from "#lib/components/lines/finder.svelte.ts";
	import {
		clearHighlights,
		paintHighlights,
		textRange
	} from "#lib/components/lines/highlight.ts";
	import { findMatches, MATCH_LIMIT, type LineMatch } from "#lib/components/lines/search.ts";

	interface Props {
		steps: LogStep[];
		status: LogStreamStatus;
		workflowStatus: PipelineStatus;
		// stream error frame if spindle sent one
		error?: string | null;
		dockTop?: () => number;
		onScrollExtent?: (max: number) => void;
		onready?: (scrollToStep: (id: number) => void) => void;
		onvisiblestep?: (id: number | undefined) => void;
	}

	let {
		steps,
		status,
		workflowStatus,
		error = null,
		dockTop,
		onScrollExtent,
		onready,
		onvisiblestep
	}: Props = $props();

	const animate = untrack(() => isLive(workflowStatus));

	const live = $derived(
		isLive(workflowStatus) || (animate && (status === "connecting" || status === "streaming"))
	);

	let viewport = $state<HTMLDivElement | null>(null);
	let sizer = $state<HTMLDivElement | null>(null);
	let scrollTop = $state(0);
	let detached = $state(false);
	let selecting = $state(false);
	let pressing = $state(false);
	let touching = $state(false);
	const opened = new SvelteMap<number, boolean>();
	const autoFolded = new SvelteSet<number>();
	const lastStatus: Record<number, StepStatus> = {};

	const holding = $derived(selecting || pressing || touching);
	const following = $derived(live && !detached && !holding);

	const statuses = $derived(stepStatuses(steps, workflowStatus));
	const statusById = $derived(new Map(steps.map((step, i) => [step.id, statuses[i]])));

	const folds = (step: LogStep, index: number): boolean => {
		const decided = opened.get(step.id);
		if (decided !== undefined) return !decided;
		const stepStatus = statuses[index];
		const open =
			stepStatus === "error" || stepStatus === "active" || index === steps.length - 1;
		return (
			!open && (step.system || autoFolded.has(step.id) || (!animate && stepStatus === "done"))
		);
	};
	const collapsed = $derived(new Set(steps.filter(folds).map((step) => step.id)));
	const rows = $derived(toRows(steps, collapsed));
	const headerAbove = (index: number): number => {
		for (let i = Math.min(index, rows.length - 1); i >= 0; i--) {
			if (rows[i]?.kind === "step") return i;
		}
		return -1;
	};

	const rangeExtractor = (range: Parameters<typeof defaultRangeExtractor>[0]) => {
		const indexes = defaultRangeExtractor(range);
		let top = range.startIndex;
		if (following) {
			const span = range.endIndex - range.startIndex + 1 + range.overscan;
			top = Math.max(0, range.count - span);
			for (let i = top; i < range.count; i++) indexes.push(i);
		}
		for (const from of [range.startIndex, top]) {
			const header = headerAbove(from);
			if (header !== -1) indexes.push(header);
		}
		return indexes.sort((a, b) => a - b).filter((index, i, sorted) => index !== sorted[i - 1]);
	};

	const syncPage = () => {
		const scroller = viewport;
		if (!scroller || !dockTop) return;
		onScrollExtent?.(followPage(scroller, dockTop()));
	};

	const scrollPage = (top: number, behavior: ScrollBehavior = "instant") => {
		if (!dockTop) return;
		syncPage();
		const target = top > 0 ? dockTop() + top : Math.min(window.scrollY, dockTop());
		window.scrollTo({ top: target, behavior });
		syncPage();
	};

	const scrollToFn: VirtualizerOptions<HTMLDivElement, HTMLElement>["scrollToFn"] = (
		offset,
		options,
		instance
	) => {
		if (dockTop) {
			scrollPage(
				offset + (options.adjustments ?? 0),
				options.behavior === "smooth" ? "smooth" : "instant"
			);
		} else elementScroll(offset, options, instance);
	};

	$effect(() => {
		const scroller = viewport;
		const content = sizer;
		if (!scroller || !content || !dockTop) return;
		syncPage();
		const observer = new ResizeObserver(syncPage);
		observer.observe(scroller);
		observer.observe(content);
		const offScroll = on(window, "scroll", syncPage, { passive: true });
		const offResize = on(window, "resize", syncPage);
		return () => {
			observer.disconnect();
			offScroll();
			offResize();
			onScrollExtent?.(0);
		};
	});

	const virtualizer = createVirtualizer<HTMLDivElement, HTMLElement>({
		count: 0,
		getScrollElement: () => viewport,
		estimateSize: () => ROW_HEIGHT.line,
		measureElement: (element) => Math.round(element.getBoundingClientRect().height),
		overscan: 24,
		paddingEnd: END_PADDING,
		rangeExtractor,
		scrollToFn
	});

	$effect.pre(() => {
		const current = rows;
		const scroller = viewport;
		untrack(() =>
			$virtualizer.setOptions({
				count: current.length,
				getScrollElement: () => scroller,
				estimateSize: (index) =>
					current[index] ? ROW_HEIGHT[current[index].kind] : ROW_HEIGHT.line,
				getItemKey: (index) => (current[index] ? rowKey(current[index]) : index),
				rangeExtractor
			})
		);
	});

	const pin = (scroller: HTMLElement) => {
		if (distanceFromEnd(scroller) >= 1) {
			if (dockTop) scrollPage(scroller.scrollHeight - scroller.clientHeight);
			else scroller.scrollTop = scroller.scrollHeight;
		}
		scrollTop = scroller.scrollTop;
	};

	$effect(() => {
		void $virtualizer.getTotalSize();
		const scroller = viewport;
		if (!scroller || !following) return;
		pin(scroller);
	});

	// a pane that changes size under a rider moves the tail without firing a scroll, so the
	// bottom is pinned again whenever the box grows or shrinks
	$effect(() => {
		const scroller = viewport;
		if (!scroller) return;
		const observer = new ResizeObserver(() => {
			if (following) pin(scroller);
		});
		observer.observe(scroller);
		return () => observer.disconnect();
	});

	$effect(() => {
		const current = steps;
		const currentStatuses = statuses;
		const canFold = following;
		untrack(() => {
			current.forEach((step, index) => {
				const previous = lastStatus[step.id];
				const next = currentStatuses[index];
				lastStatus[step.id] = next;
				if (previous === undefined || previous === next) return;
				if (next === "done" && canFold) autoFolded.add(step.id);
			});
		});
	});

	const onscroll = () => {
		const scroller = viewport;
		if (!scroller) return;
		const previous = scrollTop;
		scrollTop = scroller.scrollTop;
		if (scrollTop < previous) {
			if (holding) detached = true;
			return;
		}
		if (distanceFromEnd(scroller) <= END_SLACK) detached = false;
	};

	// firefox animates a wheel scroll, so its scroll event can land after the next
	// append pinned us back to the end. the wheel itself says the reader wants out
	const onwheel = (event: WheelEvent) => {
		const scroller = viewport;
		if (!scroller || event.deltaY >= 0) return;
		if (scroller.scrollTop === 0) return;
		detached = true;
	};

	const onkeydown = (event: KeyboardEvent) => {
		const scroller = viewport;
		if (!scroller || scroller.scrollTop === 0) return;
		if (!(event.target instanceof Node) || !scroller.contains(event.target)) return;
		if (event.key === "ArrowUp" || event.key === "PageUp" || event.key === "Home") {
			detached = true;
		}
	};

	const onpointerdown = (event: PointerEvent) => {
		const scroller = viewport;
		pressing =
			scroller !== null && event.target instanceof Node && scroller.contains(event.target);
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
	};

	const frame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

	// rows that have never been painted are laid out from a single-line estimate, so a far
	// jump lands wherever the wrapped lines in between happened to put it. scroll, then
	// correct against the header's real position until the step sits at the top.
	const alignStep = async (index: number) => {
		const scroller = viewport;
		if (!scroller) return null;
		for (let pass = 0; pass < 3; pass++) {
			$virtualizer.scrollToIndex(index, { align: "start" });
			await frame();
			await tick();
			const header = scroller.querySelector<HTMLElement>(`[data-index="${index}"] button`);
			if (!header) continue;
			const delta = header.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
			if (Math.abs(delta) <= 1) break;
			if (dockTop) scrollPage(scroller.scrollTop + delta);
			else scroller.scrollTop += delta;
		}
		return scroller.querySelector<HTMLElement>(`[data-index="${index}"] button`);
	};

	const revealStep = async (id: number) => {
		if (!steps.some((step) => step.id === id)) return;
		detached = true;
		opened.set(id, true);
		await tick();
		const index = rows.findIndex((row) => row.kind === "step" && row.step.id === id);
		if (index === -1) return;
		const header = await alignStep(index);
		header?.focus({ preventScroll: true });
	};

	const revealLine = async (id: number, number: number) => {
		detached = true;
		opened.set(id, true);
		await tick();
		const index = rows.findIndex(
			(row) => row.kind === "line" && row.step.id === id && row.number === number
		);
		if (index !== -1) $virtualizer.scrollToIndex(index, { align: "center" });
	};

	const scrollToStep = (id: number) => {
		void revealStep(id).catch(() => undefined);
	};

	$effect(() => {
		untrack(() => onready?.(scrollToStep));
	});

	// the end comes from the virtualizer, because a growing log moves it without
	// firing a scroll event
	const behindTail = $derived.by(() => {
		const scroller = viewport;
		if (!live || following || !scroller) return false;
		return $virtualizer.getTotalSize() - scroller.clientHeight - scrollTop > NEAR_END;
	});

	const stickyInfo = $derived.by(() => {
		if (scrollTop <= 0) return null;
		// the deepest step header that has crossed the top edge. the copy holds that spot
		// until the next header reaches it, so nothing is ever sliced in half at the edge
		let active: { step: LogStep; index: number; start: number } | null = null;
		let incoming: number | null = null;
		for (const item of $virtualizer.getVirtualItems()) {
			const row = rows[item.index];
			if (row?.kind !== "step") continue;
			if (item.start <= scrollTop) {
				if (!active || item.start > active.start) {
					active = { step: row.step, index: item.index, start: item.start };
				}
			} else if (incoming === null || item.start < incoming) {
				incoming = item.start;
			}
		}
		if (!active) return null;
		const overlap = incoming === null ? 0 : ROW_HEIGHT.step - (incoming - scrollTop);
		return { ...active, covered: Math.min(1, Math.max(0, overlap / ROW_HEIGHT.step)) };
	});

	const visibleStep = $derived.by(() => {
		if (stickyInfo) return stickyInfo.step.id;
		const first = rows[0];
		return first?.kind === "step" ? first.step.id : undefined;
	});

	$effect(() => {
		const id = visibleStep;
		untrack(() => onvisiblestep?.(id));
	});

	type LogVirtualizer = SvelteVirtualizer<HTMLDivElement, HTMLElement>;

	const measure = (node: HTMLElement, instance: LogVirtualizer) => {
		instance.measureElement(node);
		return { update: (next: LogVirtualizer) => next.measureElement(node) };
	};

	const toggle = (id: number) => {
		opened.set(id, collapsed.has(id));
	};

	const classes = workflowLogs;

	interface LogMatch extends LineMatch {
		stepId: number;
	}

	const finder = new Finder<LogMatch>((query) => {
		const found: LogMatch[] = [];
		if (query === "") return found;
		for (const step of steps) {
			if (found.length >= MATCH_LIMIT) break;
			for (const match of findMatches(
				step.lines.map(htmlText),
				query,
				MATCH_LIMIT - found.length
			)) {
				found.push({ ...match, stepId: step.id });
			}
		}
		return found;
	});

	const matchesByRow = $derived.by(() => {
		const byRow: Record<string, number[]> = {};
		finder.matches.forEach((match, index) => {
			(byRow[`line:${match.stepId}:${match.line}`] ??= []).push(index);
		});
		return byRow;
	});

	let revealedMatch = "";

	$effect(() => {
		const match = finder.match;
		if (!match) return;
		const key = `${match.stepId}:${match.line}:${match.start}`;
		if (key === revealedMatch) return;
		revealedMatch = key;
		void revealLine(match.stepId, match.line);
	});

	$effect(() => {
		void $virtualizer.getVirtualItems();
		const all = finder.matches;
		const byRow = matchesByRow;
		const current = finder.current;
		const scroller = viewport;
		if (!scroller || all.length === 0) {
			clearHighlights();
			return;
		}
		const ranges: Range[] = [];
		let active: Range | null = null;
		for (const body of scroller.querySelectorAll<HTMLElement>("[data-log-line]")) {
			const line = body.lastElementChild;
			if (!line) continue;
			for (const index of byRow[body.dataset.logLine ?? ""] ?? []) {
				const range = textRange(line, all[index].start, all[index].end);
				if (!range) continue;
				ranges.push(range);
				if (index === current) active = range;
			}
		}
		paintHighlights(ranges, active);
		return clearHighlights;
	});
</script>

<svelte:window onkeydown={finder.onkeydown} />

<svelte:document
	{onselectionchange}
	{onkeydown}
	{onpointerdown}
	onpointerup={() => (pressing = false)}
	onpointercancel={() => (pressing = false)}
	onpointermove={(event) => {
		// a release outside the window never reaches us
		if (event.buttons === 0) pressing = false;
	}}
/>

{#snippet headerContent(step: LogStep, slots: HeaderSlots)}
	{@const stepStatus = statusById.get(step.id) ?? "pending"}
	<StepStatusIcon status={stepStatus} {animate} />
	{#if stepStatus === "active"}
		<ShimmerText color="inherit" class={slots.name()}>{step.name}</ShimmerText>
	{:else}
		<span class={slots.name()}>{step.name}</span>
	{/if}
	<Elapsed
		start={step.startedAt}
		end={step.finishedAt}
		running={stepStatus === "active"}
		class={slots.elapsed()}
	/>
	{#if collapsed.has(step.id)}
		<ChevronRight class={slots.chevron()} aria-hidden="true" />
	{:else}
		<ChevronDown class={slots.chevron()} aria-hidden="true" />
	{/if}
{/snippet}

{#if steps.length === 0}
	<div class={classes().empty()}>
		{#if status === "connecting"}
			<Spinner class="size-4" /> Waiting for the spindle
		{:else if status === "dropped"}
			<TriangleAlert class="size-4" aria-hidden="true" /> Lost the connection to the spindle
		{:else}
			<TriangleAlert class="size-4" aria-hidden="true" /> No logs for this workflow
		{/if}
	</div>
{:else}
	<div class="relative flex min-h-0 grow flex-col px-xs pt-xs">
		{#if finder.open}
			<LineSearch
				label="Find in logs"
				bind:query={finder.query}
				bind:input={finder.input}
				total={finder.matches.length}
				current={finder.current}
				onstep={(delta) => finder.step(delta)}
				onclose={() => finder.close()}
				class="mb-xs rounded-sm border border-border-default bg-background-default p-xs"
			/>
		{/if}
		<div class="flex min-h-0 grow flex-col overflow-hidden rounded-t-md">
			<div
				bind:this={viewport}
				{onscroll}
				{onwheel}
				ontouchstart={() => (touching = true)}
				ontouchend={() => (touching = false)}
				ontouchcancel={() => (touching = false)}
				class={classes({ paged: dockTop !== undefined }).viewport()}
			>
				{#if stickyInfo}
					{@const slots = classes({
						collapsed: collapsed.has(stickyInfo.step.id),
						first: rows[stickyInfo.index - 1]?.kind === "step",
						last: isLastRow(rows, stickyInfo.index),
						stepStatus: statusById.get(stickyInfo.step.id)
					})}
					{@const edge = ROW_HEIGHT.step * (1 - stickyInfo.covered)}
					{@const mask = `mask-image: linear-gradient(to bottom, #000 ${edge - 16}px, transparent ${edge}px)`}
					<!-- the negative margin is one whole step row, so this copy lands exactly over
				     the real one. it only stays right while ROW_HEIGHT.step is 2.75rem -->
					<div class="pointer-events-auto sticky top-0 z-20 -mb-11 w-full">
						<button
							type="button"
							class={slots.header()}
							style="min-height: {ROW_HEIGHT.step}px"
							aria-expanded={!collapsed.has(stickyInfo.step.id)}
							aria-current={statusById.get(stickyInfo.step.id) === "active"
								? "step"
								: undefined}
							onclick={() => toggle(stickyInfo.step.id)}
						>
							<!-- the incoming card is an opaque edge crossing this title, so the line
						     dissolves just above it instead of being sliced by its border -->
							<div
								class="flex w-full items-center gap-xs self-stretch"
								style={stickyInfo.covered > 0 ? mask : undefined}
							>
								{@render headerContent(stickyInfo.step, slots)}
							</div>
						</button>
					</div>
				{/if}
				<div
					bind:this={sizer}
					class={classes().sizer()}
					style="height: {$virtualizer.getTotalSize()}px"
				>
					{#each $virtualizer.getVirtualItems() as item (item.key)}
						{@const row = rows[item.index]}
						{#if row}
							{@const slots = classes({
								incoming:
									row.kind === "step" && item.index > (stickyInfo?.index ?? -1),
								collapsed: row.kind === "step" && collapsed.has(row.step.id),
								first: rows[item.index - 1]?.kind === "step",
								last: isLastRow(rows, item.index),
								stepStatus:
									row.kind === "step" ? statusById.get(row.step.id) : undefined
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
										aria-current={statusById.get(row.step.id) === "active"
											? "step"
											: undefined}
										onclick={() => toggle(row.step.id)}
									>
										{@render headerContent(row.step, slots)}
									</button>
								{:else if row.kind === "command"}
									<div class={slots.body()}>
										<div class={slots.command()}>{row.command}</div>
									</div>
								{:else if row.kind === "line"}
									<div class={slots.body()} data-log-line={rowKey(row)}>
										<!-- eslint-disable-next-line svelte/no-at-html-tags -- ansi_up escapes the log text; the only markup is its own spans -->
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
		</div>
		{#if behindTail}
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
	<Error label={error} class="mt-xs" />
{:else if status === "dropped" && steps.length > 0}
	<Error label="Lost the connection to the spindle" class="mt-xs" />
{:else if status === "connecting" && steps.length > 0}
	<div class={classes().status()}><Spinner class="size-3.5" /> Reconnecting to the spindle</div>
{/if}
