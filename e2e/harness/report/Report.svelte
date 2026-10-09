<script lang="ts">
	import ChevronRight from "$icon/chevron-right";
	import CircleCheck from "$icon/circle-check";
	import Clock from "$icon/clock";
	import Copy from "$icon/copy";
	import FoldVertical from "$icon/fold-vertical";
	import UnfoldVertical from "$icon/unfold-vertical";
	import PipelineStatusIcon from "$lib/components/repo/pipelines/PipelineStatusIcon.svelte";
	import StepStatusIcon from "$lib/components/repo/pipelines/StepStatusIcon.svelte";
	import PipelineSymbol from "$lib/components/repo/pipelines/PipelineSymbol.svelte";
	import type { PipelineStatus, PipelineSummary } from "$lib/components/repo/types";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorBox from "$lib/components/ui/Error.svelte";
	import { listRows } from "$lib/components/ui/ListPanel.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import { formatDuration, plural } from "$lib/format";
	import ExchangeRow from "./ExchangeRow.svelte";
	import type { CodeLocation, FlowData, FlowStatus, ReportData, SpecData, StepData } from "./data";

	let { data }: { data: ReportData } = $props();

	interface Entry {
		spec: SpecData;
		flow: FlowData;
	}

	const icons: Record<FlowStatus, PipelineStatus> = {
		passed: "success",
		flaky: "success",
		failed: "failed",
		timedOut: "timeout",
		interrupted: "cancelled",
		skipped: "pending",
		"did not run": "pending"
	};

	const VISIBLE_BEFORE_FAIL = 3;
	const SLOW_SHARE = 0.3;
	const MIN_BAR = 1;
	// the summary line already says what broke, so the rest can start shut
	const OPEN_UP_TO = 5;
	const GROUP_SHOWN = 5;

	const broken = (flow: FlowData) => flow.status === "failed" || flow.status === "timedOut";
	const filterOf = (flow: FlowData) =>
		broken(flow)
			? "failed"
			: flow.status === "flaky" || flow.status === "passed"
				? flow.status
				: "other";
	const elapsed = (ms: number) =>
		ms < 1000
			? `${Math.round(ms)}ms`
			: ms < 10_000
				? `${(ms / 1000).toFixed(1)}s`
				: formatDuration(ms);
	const anchor = (spec: string, flow: FlowData) => `${spec}--${flow.title}`.replace(/\W+/g, "-");
	// the first line repeats the step title, the lines under it hold the reason
	const reason = (flow: FlowData) => {
		const lines = (flow.error ?? "").split("\n").map((line) => line.trim());
		const field = (name: string) =>
			lines
				.find((line) => line.startsWith(`${name}:`))
				?.slice(name.length + 1)
				.trim();
		// skip settle's header, the first ✗ line is the one that went wrong
		const crossed = lines.find((line) => line.startsWith("✗ "));
		if (crossed) {
			const [, , said] = /^✗ (.+?) {2}(.*)$/.exec(crossed) ?? [];
			const check = flow.failedStep.at(-1);
			if (!said) return crossed.slice(2);
			return said.startsWith(`${check}: `) ? said.slice(check!.length + 2) : said;
		}
		const first = lines.find(Boolean)?.replace(/^Error:\s*/, "") ?? flow.status;
		const matcher = first.match(/^expect\(.*?\)\.(\w+)\(.*failed$/)?.[1];
		if (!matcher) return first;
		const timeout = field("Timeout");
		const after = timeout ? ` after ${timeout}` : "";
		const missing = lines.slice(1).find((line) => line.startsWith("Error:"));
		if (missing) return `${matcher}: ${missing.slice(6).trim()}${after}`;
		const received = field("Received");
		const expected = field("Expected");
		return received !== undefined
			? `${matcher}: expected ${expected}, got ${received}${after}`
			: first;
	};
	const outcomes = $derived(
		(
			[
				["failed", "failed", "failed"],
				["passed", "passed", "success"],
				["flaky", "flaky", "timeout"],
				["interrupted", undefined, "cancelled"],
				["skipped", undefined, "cancelled"],
				["did not run", undefined, "pending"]
			] as const
		)
			.map(([label, show, icon]) => ({
				label,
				show,
				icon,
				count: label === "failed" ? failures.length : tally(label)
			}))
			.filter((outcome) => outcome.count > 0 || outcome.label === "passed")
	);
	const summary = $derived({
		workflows: all.map(({ flow }) => ({ status: icons[flow.status], duration: flow.duration }))
	} as unknown as PipelineSummary);
	const freshSubtitle = (flow: FlowData, step: StepData) => {
		const at = flow.steps.indexOf(step);
		const before = flow.steps[at - 1];
		const repo = (before?.notes?.repo as { name?: string } | undefined)?.name;
		return at <= 0 || (repo ?? before.subtitle) !== step.subtitle;
	};
	const rowNote = (flow: FlowData, step: StepData) =>
		step.notes?.arrived
			? `arrived ${step.notes.arrived}`
			: (step.subject ?? (freshSubtitle(flow, step) && step.subtitle));
	const factsOf = (step: StepData): [string, string][] => [
		...Object.entries(step.params ?? {}),
		...Object.entries(step.notes ?? {}).map(([key, value]): [string, string] => [
			key,
			typeof value === "string" ? value : JSON.stringify(value)
		])
	];
	const hasRecord = (step: StepData) => Boolean(step.exchanges?.length || factsOf(step).length);
	const absolute = (file: string) => (file.startsWith("/") ? file : `${data.root}/${file}`);
	// a plain file href so dragging works, the script turns a click into a copy
	const locationAttrs = ({ file, line }: CodeLocation) => ({
		href: `file://${absolute(file)}`,
		draggable: true,
		"data-loc": `${file}:${line}`,
		"data-abs": `${absolute(file)}:${line}`
	});
	const haystack = (spec: SpecData, flow: FlowData) =>
		[
			spec.name,
			flow.title,
			...flow.failedStep,
			...flow.steps.map((step) => step.title),
			...flow.steps.flatMap(factsOf).map(([, value]) => value.slice(0, 300)),
			flow.error?.slice(0, 2000) ?? ""
		]
			.join("\n")
			.toLowerCase();
	// the top trace step is the long "trace … through …" title, so use the hop under it
	const where = (flow: FlowData) =>
		(flow.failedStep.length > 1 && flow.error?.includes("\n  ✗ ")
			? flow.failedStep.slice(1).join(" › ")
			: flow.failedStep.at(-1)) ?? "";

	const all = $derived(data.specs.flatMap((spec) => spec.flows.map((flow) => ({ spec, flow }))));
	const failures = $derived(all.filter(({ flow }) => broken(flow)));
	const tally = (status: FlowStatus) => all.filter(({ flow }) => flow.status === status).length;

	const brief = (text: string) =>
		text
			.replace(/(gave up after [\d.]+m?s).*$/, "$1")
			.replace(/at:\/\/[^\s,]+\/([\w.:-]+)/g, "at://…/$1")
			.replace(/\b(baf[a-z2-7]{6})[a-z2-7]{12,}([a-z2-7]{4})\b/g, "$1…$2")
			.replace(/\b([0-9a-f]{8})[0-9a-f]{40,}([0-9a-f]{4})\b/g, "$1…$2");

	// mask accounts, repos and records so the same failure groups across flows
	const masked = (text: string) =>
		text
			.replace(/at:\/\/\S+/g, "at://…")
			.replace(/did:[a-z]+:[\w.:%-]+/g, "did:…")
			.replace(/\bbaf[a-z2-7]{8,}(\.\.\.[a-z2-7]+)?/g, "cid…")
			.replace(/\be2e-[a-z0-9]+/g, "e2e-…")
			.replace(/\b[0-9a-f]{8}\.\.\.[0-9a-f]{4}\b/g, "…");

	const groups = $derived.by(() => {
		const byKey = new Map<string, Entry[]>();
		for (const entry of failures) {
			const key = masked(`${where(entry.flow)}\n${reason(entry.flow)}`);
			byKey.set(key, [...(byKey.get(key) ?? []), entry]);
		}
		return [...byKey.values()].sort((a, b) => b.length - a.length);
	});
	const shared = $derived(groups.filter((group) => group.length > 1));
	const alone = $derived(groups.filter((group) => group.length === 1).map(([entry]) => entry));
	const slowest = $derived(
		all
			.filter(({ flow }) => flow.status !== "did not run")
			.sort((a, b) => b.flow.duration - a.flow.duration)
			.slice(0, 8)
	);

	const specStatus = (spec: SpecData): PipelineStatus =>
		spec.flows.some(broken)
			? "failed"
			: spec.flows.every((flow) => flow.status === "passed" || flow.status === "flaky")
				? "success"
				: "cancelled";
	const failedFirst = (spec: SpecData) =>
		[...spec.flows].sort((a, b) => Number(broken(b)) - Number(broken(a)));
	const started = $derived(new Date(data.started).toLocaleString("en-GB"));

	const bar = (flow: FlowData, step: StepData) => {
		const total = Math.max(flow.duration, 1);
		const left = Math.min((step.start / total) * 100, 100 - MIN_BAR);
		const width = Math.max((step.duration / total) * 100, MIN_BAR);
		return `left:${left.toFixed(2)}%;width:${Math.min(width, 100 - left).toFixed(2)}%`;
	};
	const slow = (flow: FlowData, step: StepData) =>
		step.duration / Math.max(flow.duration, 1) >= SLOW_SHARE;
	const tint = (flow: FlowData, step: StepData) =>
		step.failed
			? "bg-background-danger-subtle"
			: slow(flow, step)
				? "bg-background-warning-subtle-hover"
				: "bg-background-info-subtle-hover";
	const split = (flow: FlowData) => {
		const failing = flow.steps.findIndex((step) => step.failed);
		const cut = failing < 0 ? 0 : Math.max(0, failing - VISIBLE_BEFORE_FAIL);
		return { hidden: flow.steps.slice(0, cut), shown: flow.steps.slice(cut) };
	};
</script>

{#snippet cause(flow: FlowData)}
	{#if where(flow)}<span class="font-medium">{where(flow)}</span>{" · "}{/if}{brief(reason(flow))}
{/snippet}

{#snippet stepLine(flow: FlowData, step: StepData, depth: number, tag = "div")}
	{@const note = rowNote(flow, step)}
	<svelte:element
		this={tag}
		class="group/step relative flex h-8 items-center gap-2.5 pr-md"
		style="padding-left: calc(var(--spacing-md) + {depth * 1.25}rem)"
	>
		<span
			class={["absolute inset-y-0", tint(flow, step)]}
			style={bar(flow, step)}
			aria-hidden="true"
		></span>
		<span
			class="absolute inset-0 group-hover/step:bg-foreground-default/7 dark:group-hover/step:bg-foreground-default/10"
			aria-hidden="true"
		></span>
		<StepStatusIcon status={step.failed ? "error" : "done"} animate={false} class="relative" />
		<span
			class={[
				"relative min-w-0 truncate",
				depth > 0 && "typography-paragraph-small",
				step.failed && "font-medium text-foreground-danger-strong"
			]}
			title={step.title}>{step.title}</span
		>
		{#if note}
			<span
				class="relative hidden shrink-0 typography-paragraph-small text-foreground-subtle sm:inline"
				>{note}</span
			>
		{/if}
		{#if tag === "summary"}
			<ChevronRight
				class="relative size-3.5 shrink-0 text-foreground-muted transition-transform group-open/sub:rotate-90"
				aria-hidden="true"
			/>
		{/if}
		<span class="flex-1"></span>
		{#if step.location}
			<a
				{...locationAttrs(step.location)}
				class="relative hidden shrink-0 typography-monospace-small text-foreground-subtle hover:text-foreground-default hover:underline sm:inline"
				title="click to copy, shift-click copies the absolute path, drag into an editor{step.via
					? `, through ${step.via.file}:${step.via.line}`
					: ''}">{step.location.file}:{step.location.line}</a
			>
		{/if}
		<span
			class={[
				"relative w-14 shrink-0 text-right typography-monospace-small tabular-nums",
				slow(flow, step) || step.failed
					? "font-semibold text-foreground-default"
					: "text-foreground-muted"
			]}>{elapsed(step.duration)}</span
		>
	</svelte:element>
{/snippet}

{#snippet stepRow(flow: FlowData, step: StepData, depth = 0)}
	{@const recorded = hasRecord(step)}
	<li>
		{#if step.children.length || recorded}
			<details class="group/sub" open={broken(flow) && (step.failed || step.children.length > 0)}>
				{@render stepLine(flow, step, depth, "summary")}
				{#if recorded}
					{@render stepRecord(step, depth)}
				{/if}
				{#if step.children.length}
					<ol>
						{#each step.children as child, index (index)}
							{@render stepRow(flow, child, depth + 1)}
						{/each}
					</ol>
				{/if}
			</details>
		{:else}
			{@render stepLine(flow, step, depth)}
		{/if}
	</li>
{/snippet}

{#snippet stepRecord(step: StepData, depth: number)}
	{@const facts = factsOf(step)}
	<div
		class="flex min-w-0 flex-col gap-xs py-xs pr-md"
		style="padding-left: calc(var(--spacing-md) + {depth * 1.25 + 1.6}rem)"
	>
		{#if facts.length}
			<dl
				class="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-sm gap-y-3xs typography-paragraph-small"
			>
				{#each facts as [key, value] (key)}
					<dt class="text-foreground-muted">{key}</dt>
					<dd class="min-w-0 typography-monospace-small break-all text-foreground-default">
						{value}
					</dd>
				{/each}
			</dl>
		{/if}
		{#if step.exchanges?.length}
			<div class="flex items-center gap-xs typography-paragraph-small text-foreground-muted">
				<span>{step.exchanges.length} {plural(step.exchanges.length, "request", "requests")}</span>
				<button
					type="button"
					data-copy-all
					hidden
					class="cursor-pointer underline hover:text-foreground-default">copy all as curl</button
				>
			</div>
			<ul class="flex min-w-0 flex-col rounded-md bg-background-inset">
				{#each step.exchanges as exchange, index (index)}
					<ExchangeRow {exchange} />
				{/each}
			</ul>
		{/if}
	</div>
{/snippet}

{#snippet flowCard(
	spec: SpecData,
	flow: FlowData,
	open: boolean,
	place: "group" | "alone" | "spec" = "alone"
)}
	{@const { hidden, shown } = split(flow)}
	{@const failingStep = flow.steps.find((step) => step.failed)}
	{@const failing = failingStep?.location}
	<details
		{open}
		id={place === "spec" ? undefined : anchor(spec.name, flow)}
		class="group/flow scroll-mt-24"
		data-status={filterOf(flow)}
		data-key={anchor(spec.name, flow)}
		data-search={haystack(spec, flow)}
	>
		<summary class="flex items-start gap-xs px-md py-sm hover:bg-background-subtle">
			<ChevronRight
				class="mt-1 size-3.5 shrink-0 text-foreground-muted transition-transform group-open/flow:rotate-90"
				aria-hidden="true"
			/>
			{#if place === "spec"}
				<PipelineStatusIcon status={icons[flow.status]} colored class="mt-0.5" />
			{/if}
			<span class="flex min-w-0 flex-1 flex-col gap-3xs">
				<span class="wrap-break-word">
					{#if place === "spec"}
						{flow.title}
					{:else}
						<span class="text-foreground-muted">{spec.name} ›</span>
						<span class="font-medium">{flow.title}</span>
					{/if}
				</span>
				{#if broken(flow) && place !== "group"}
					<span class="typography-paragraph-small wrap-break-word text-foreground-danger-strong">
						{@render cause(flow)}
					</span>
				{/if}
				<span data-hit hidden class="typography-paragraph-small text-foreground-muted"></span>
			</span>
			{#if flow.status === "flaky"}
				<Tag color="warning">flaky</Tag>
			{:else if filterOf(flow) === "other"}
				<Tag color="gray">{flow.status}</Tag>
			{/if}
			{#if flow.attempts > 1}
				<Tag color="gray">{flow.attempts} attempts</Tag>
			{/if}
			<span
				class="inline-flex shrink-0 items-center gap-2xs font-medium tabular-nums"
				title="total time of this flow"
			>
				<Clock class="size-3.5 text-foreground-muted" aria-hidden="true" />
				{elapsed(flow.duration)}
			</span>
		</summary>
		{#if flow.steps.length}
			<ol class="flex flex-col border-t border-border-default py-xs">
				{#if hidden.length}
					<li>
						<details class="group/hidden">
							<summary
								class="flex h-8 items-center gap-2.5 px-md typography-paragraph-small text-foreground-muted hover:text-foreground-default"
							>
								<ChevronRight
									class="size-3.5 shrink-0 transition-transform group-open/hidden:rotate-90"
									aria-hidden="true"
								/>
								{hidden.length} earlier {plural(hidden.length, "step", "steps")} passed
							</summary>
							<ol class="flex flex-col">
								{#each hidden as step, index (index)}
									{@render stepRow(flow, step)}
								{/each}
							</ol>
						</details>
					</li>
				{/if}
				{#each shown as step, index (index)}
					{@render stepRow(flow, step)}
				{/each}
			</ol>
		{/if}
		{#if broken(flow)}
			<div class="flex flex-col gap-sm border-t border-border-default p-md">
				{#if failing}
					<div class="flex flex-wrap items-center gap-xs typography-paragraph-small">
						<span class="text-foreground-muted">failed at</span>
						<a
							{...locationAttrs(failing)}
							title="click to copy, shift-click copies the absolute path, drag into an editor"
							class="cursor-copy rounded-md bg-background-danger-subtle px-xs py-3xs typography-monospace-regular font-medium text-foreground-danger-strong no-underline hover:underline"
							>{failing.file}:{failing.line}</a
						>
						<button
							type="button"
							data-copy={`${absolute(failing.file)}:${failing.line}`}
							hidden
							class="cursor-pointer rounded-md px-2xs typography-paragraph-small text-foreground-muted underline hover:text-foreground-default"
							>copy full path</button
						>
						{#if failingStep?.via}
							<span class="text-foreground-muted">through</span>
							<a
								{...locationAttrs(failingStep.via)}
								class="typography-monospace-small text-foreground-muted no-underline hover:underline"
								>{failingStep.via.file}:{failingStep.via.line}</a
							>
						{/if}
					</div>
				{/if}
				{#if flow.failedStep.length > 1}
					<ErrorBox label="at {flow.failedStep.join(' › ')}" />
				{/if}
				{#if flow.error}
					<pre
						class="max-h-80 overflow-auto rounded-md bg-background-inset px-sm py-xs typography-monospace-small whitespace-pre text-foreground-default">{flow.error}</pre>
				{/if}
				{#if flow.trace}
					<code
						class="block rounded-md bg-background-inset px-sm py-xs typography-monospace-small break-all text-foreground-default select-all"
						title="click once to select">pnpm exec playwright show-trace {flow.trace}</code
					>
				{/if}
			</div>
		{/if}
	</details>
{/snippet}

<div class="sticky top-0 z-10 border-b border-border-default bg-background-canvas">
	<div class="mx-auto flex w-full max-w-page flex-wrap items-center gap-x-md gap-y-xs px-md py-sm">
		<h1 class="typography-heading-4">e2e run</h1>
		<div class="flex flex-wrap items-center gap-3xs" role="group" aria-label="flows by outcome">
			{#if outcomes.length > 1}
				<PipelineSymbol pipeline={summary} class="mr-2xs size-4" />
			{/if}
			{#each outcomes as outcome (outcome.label)}
				{#snippet face()}
					<PipelineStatusIcon status={outcome.icon} colored />
					<span><span class="font-medium tabular-nums">{outcome.count}</span> {outcome.label}</span>
				{/snippet}
				{#if outcome.show}
					<Button
						variant="ghost"
						size="small"
						data-show={outcome.show}
						title="show {outcome.label} flows"
						class="aria-pressed:bg-background-default aria-pressed:edge-ring-inset"
					>
						{@render face()}
					</Button>
				{:else}
					<span class="inline-flex items-center gap-2xs px-2 typography-paragraph-small">
						{@render face()}
					</span>
				{/if}
			{/each}
		</div>
		<span class="inline-flex items-center gap-2xs typography-paragraph-small text-foreground-muted">
			<Clock class="size-3.5" aria-hidden="true" />
			{elapsed(data.duration)}
			<Separator variant="dot" />
			{started}
		</span>
		<div class="ml-auto flex w-full flex-wrap items-center gap-xs sm:w-auto">
			<label id="search-box" class="hidden min-w-0 flex-1 items-center gap-xs sm:w-64 sm:flex-none">
				<input
					id="search"
					type="search"
					placeholder="search flows, steps, errors  /"
					aria-label="search flows"
					autocomplete="off"
					class="h-8 w-full min-w-0 rounded-md bg-background-default px-sm typography-paragraph-small text-foreground-default edge-ring placeholder:text-foreground-placeholder focus:outline-2 focus:outline-border-focus"
				/>
			</label>
			<span id="search-count" class="typography-paragraph-small text-foreground-muted tabular-nums"
			></span>
			<select
				id="show"
				aria-label="which flows to show"
				class="h-8 rounded-md bg-background-default px-xs typography-paragraph-small text-foreground-default edge-ring"
			>
				{#if failures.length}
					<option value="failed" selected>failed flows ({failures.length})</option>
				{/if}
				{#if tally("flaky")}
					<option value="flaky">flaky flows ({tally("flaky")})</option>
				{/if}
				<option value="passed">passed flows ({tally("passed")})</option>
				<option value="all" selected={!failures.length}>all flows ({all.length})</option>
			</select>
		</div>
	</div>
</div>

<!-- the script clones this per body, inlining it would be over half the file -->
<template id="body-tools">
	<div class="flex items-center gap-3xs">
		<div data-json-only class="flex items-center gap-3xs">
			<Button variant="ghost" size="mini" data-view="tree" aria-pressed="true">tree</Button>
			<Button variant="ghost" size="mini" data-view="raw" aria-pressed="false">raw</Button>
			<Button
				variant="ghost"
				size="mini"
				icon={UnfoldVertical}
				data-unfold
				aria-label="expand all"
				title="expand all"
			/>
			<Button
				variant="ghost"
				size="mini"
				icon={FoldVertical}
				data-fold-all
				aria-label="collapse all"
				title="collapse all"
			/>
		</div>
		<Button
			variant="ghost"
			size="mini"
			icon={Copy}
			data-copy-body
			title="copy the body exactly as it was sent">copy raw</Button
		>
	</div>
</template>

<template id="json-caret">
	<ChevronRight class="size-3 shrink-0 text-foreground-muted" aria-hidden="true" />
</template>

<main class="mx-auto flex w-full max-w-page flex-col gap-2xl px-md py-xl">
	<p id="search-empty" hidden class="px-xs text-foreground-muted">nothing matches the search</p>
	{#each data.errors as message, index (index)}
		<ErrorBox label={message} size="large" />
	{/each}

	<section class="flex flex-col gap-md" data-section="failures">
		<h2 class="px-xs typography-paragraph-large font-medium">
			{failures.length}
			{plural(failures.length, "failure", "failures")}
			{#if groups.length < failures.length}
				<span class="text-foreground-muted">in {groups.length} groups</span>
			{/if}
		</h2>
		{#each shared as group, index (index)}
			<Card padding="none" data-group>
				<div
					class="flex flex-wrap items-baseline gap-x-xs border-b border-border-default bg-background-danger-subtle px-md py-sm text-foreground-danger-strong"
				>
					<span class="font-semibold" data-count={group.length}>{group.length} flows</span>
					<span>failed the same way:</span>
					<span class="min-w-0 wrap-break-word">{@render cause(group[0].flow)}</span>
				</div>
				<div class={listRows}>
					{#each group.slice(0, GROUP_SHOWN) as { spec, flow }, position (anchor(spec.name, flow))}
						{@render flowCard(spec, flow, position === 0 && failures.length <= OPEN_UP_TO, "group")}
					{/each}
					{#if group.length > GROUP_SHOWN}
						{@const more = group.length - GROUP_SHOWN}
						<details class="group/more" data-fold>
							<summary
								class="flex items-center gap-xs px-md py-sm typography-paragraph-small text-foreground-muted hover:text-foreground-default"
							>
								<ChevronRight
									class="size-3.5 shrink-0 transition-transform group-open/more:rotate-90"
									aria-hidden="true"
								/>
								{more} more {plural(more, "flow", "flows")} failed the same way
							</summary>
							<div class="{listRows} border-t border-border-default">
								{#each group.slice(GROUP_SHOWN) as { spec, flow } (anchor(spec.name, flow))}
									{@render flowCard(spec, flow, false, "group")}
								{/each}
							</div>
						</details>
					{/if}
				</div>
			</Card>
		{/each}
		{#if alone.length}
			<Card padding="none" data-group>
				<div class={listRows}>
					{#each alone as { spec, flow } (anchor(spec.name, flow))}
						{@render flowCard(spec, flow, failures.length <= OPEN_UP_TO)}
					{/each}
				</div>
			</Card>
		{/if}
		{#if !failures.length}
			<EmptyState
				icon={CircleCheck}
				message="all {all.length} {plural(all.length, 'flow', 'flows')} passed"
			/>
		{/if}
	</section>

	<section class="flex flex-col gap-md" data-section="specs">
		<h2 class="px-xs typography-paragraph-large font-medium">specs</h2>
		{#each data.specs as spec (spec.name)}
			{@const passed = spec.flows.filter((flow) => icons[flow.status] === "success").length}
			<details open={spec.flows.some(broken)} class="group/spec" data-spec data-group data-fold>
				<summary
					class="flex items-center gap-xs rounded-md px-xs py-xs hover:bg-background-inset"
				>
					<ChevronRight
						class="size-3.5 shrink-0 text-foreground-muted transition-transform group-open/spec:rotate-90"
						aria-hidden="true"
					/>
					<PipelineStatusIcon status={specStatus(spec)} colored />
					<span class="flex-1 font-medium">{spec.name}</span>
					<span class="typography-paragraph-small text-foreground-muted tabular-nums"
						>{passed}/{spec.flows.length}</span
					>
				</summary>
				<Card padding="none" class="mt-xs">
					<div class={listRows}>
						{#each failedFirst(spec) as flow (flow.title)}
							{@render flowCard(spec, flow, false, "spec")}
						{/each}
					</div>
				</Card>
			</details>
		{/each}
	</section>

	<section class="flex flex-col gap-md" data-section="slowest">
		<h2 class="px-xs typography-paragraph-large font-medium">slowest flows</h2>
		<Card padding="none">
			<div class={listRows}>
				{#each slowest as { spec, flow } (anchor(spec.name, flow))}
					{@const share = flow.duration / Math.max(slowest[0].flow.duration, 1)}
					<div class="relative flex items-center gap-xs px-md py-xs">
						<span
							class="absolute inset-y-1 left-1 rounded-sm bg-background-highlight"
							style="width:calc({(share * 100).toFixed(2)}% - 0.5rem)"
							aria-hidden="true"
						></span>
						<PipelineStatusIcon status={icons[flow.status]} colored class="relative" />
						<span class="relative min-w-0 flex-1 truncate" title={flow.title}>
							<span class="text-foreground-muted">{spec.name} ›</span>
							{flow.title}
						</span>
						<span class="relative shrink-0 typography-monospace-small font-medium tabular-nums"
							>{elapsed(flow.duration)}</span
						>
					</div>
				{/each}
			</div>
		</Card>
	</section>
</main>

<style>
	/* absolute so the tag doesn't push the row around */
	:global([data-copied]) {
		position: relative;
	}
	:global([data-copied]::after) {
		content: "copied";
		position: absolute;
		left: 50%;
		bottom: calc(100% + 4px);
		transform: translateX(-50%);
		padding: 1px 6px;
		border-radius: 4px;
		font: 500 11px/16px var(--font-sans);
		background: var(--color-foreground-default);
		color: var(--color-background-default);
		white-space: nowrap;
		pointer-events: none;
	}
	/* web buttons clip overflow, so the tag fills the button instead of floating above */
	:global(button[data-copied]::after) {
		inset: 0;
		transform: none;
		display: flex;
		align-items: center;
		justify-content: center;
		border-radius: inherit;
		padding: 0;
	}

	:global(summary) {
		list-style: none;
		cursor: pointer;
	}
	:global(summary::-webkit-details-marker) {
		display: none;
	}
	:global(::highlight(search)) {
		background-color: var(--color-background-warning-subtle-hover);
		color: var(--color-foreground-default);
	}

	/* no script, the checked radio drives the filter */
	:global(body:has(#show [value="failed"]:checked) [data-status]:not([data-status="failed"])),
	:global(body:has(#show [value="flaky"]:checked) [data-status]:not([data-status="flaky"])),
	:global(body:has(#show [value="passed"]:checked) [data-status]:not([data-status="passed"])),
	:global(body:has(#show [value="flaky"]:checked) [data-section]),
	:global(body:has(#show [value="passed"]:checked) [data-section="failures"]),
	:global(body:has(#show [value="failed"]:checked) [data-section="slowest"]),
	:global(body:has(#show [value="failed"]:checked) [data-section="specs"]),
	:global(body:has(#show [value="failed"]:checked) [data-spec]:not(:has([data-status="failed"]))),
	:global(body:has(#show [value="flaky"]:checked) [data-spec]:not(:has([data-status="flaky"]))),
	:global(body:has(#show [value="passed"]:checked) [data-spec]:not(:has([data-status="passed"]))) {
		display: none;
	}
</style>
