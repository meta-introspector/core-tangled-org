<script lang="ts">
	import type { Action } from "svelte/action";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { SvelteDate } from "svelte/reactivity";
	import BookPlus from "$icon/book-plus";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ActivityMonthPanel from "#lib/components/profile/ActivityMonthPanel.svelte";
	import { formatCount, plural } from "#lib/format.ts";
	import { remToPx } from "#lib/rem.ts";
	import {
		ACTIVITY_METRICS,
		layoutActivityChart,
		type ActivityMetric
	} from "#lib/components/profile/profileActivityChart.ts";
	import type {
		ProfileActivityData,
		ProfileActivityMonth
	} from "#lib/components/profile/types.ts";

	type Icon = Component<SvelteHTMLElements["svg"]>;

	let { activity }: { activity: ProfileActivityData } = $props();

	const uid = $props.id();
	const panelId = `${uid}-month`;

	const MONTH_COUNT = 6;
	const CURRENT_MONTH = MONTH_COUNT - 1;

	const emptyMonth = (monthsAgo: number): ProfileActivityMonth => ({
		monthsAgo,
		commits: 0,
		commitRepos: [],
		repos: [],
		issues: [],
		pulls: []
	});
	const months = $derived(
		Array.from({ length: MONTH_COUNT }, (_, index) => {
			const monthsAgo = CURRENT_MONTH - index;
			return (
				activity.months.find((month) => month.monthsAgo === monthsAgo) ??
				emptyMonth(monthsAgo)
			);
		})
	);
	const monthName = (monthsAgo: number) => {
		const date = new SvelteDate();
		date.setUTCDate(1);
		date.setUTCMonth(date.getUTCMonth() - monthsAgo);
		return new Intl.DateTimeFormat("en", { month: "long", timeZone: "UTC" }).format(date);
	};
	const metrics: { key: ActivityMetric; label: string; singular: string; icon: Icon }[] = [
		{ key: "pulls", label: "pull requests", singular: "pull request", icon: GitPullRequest },
		{ key: "commits", label: "commits", singular: "commit", icon: GitCommit },
		{ key: "repos", label: "new repositories", singular: "new repository", icon: BookPlus },
		{ key: "issues", label: "issues", singular: "issue", icon: CircleDot }
	];
	const valueOf = (month: ProfileActivityMonth, key: ActivityMetric) =>
		key === "commits" ? month.commits : month[key].length;
	const nameOf = (value: number, metric: (typeof metrics)[number]) =>
		plural(value, metric.singular, metric.label);
	const values = $derived(
		Object.fromEntries(
			ACTIVITY_METRICS.map((metric) => [
				metric,
				months.map((month) => valueOf(month, metric))
			])
		) as Record<ActivityMetric, number[]>
	);

	let availableWidth = $state(982);
	let measured = $state(false);
	let fontScale = $state(1);
	const layout = $derived(layoutActivityChart(values, availableWidth, fontScale));
	const viewport: Action<HTMLDivElement> = (node) => {
		fontScale = remToPx(1) / 16;
		let followsCurrent = true;
		let frame = 0;
		const alignCurrent = () => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				if (followsCurrent) node.scrollLeft = node.scrollWidth - node.clientWidth;
			});
		};
		const onScroll = () => {
			followsCurrent = node.scrollWidth - node.clientWidth - node.scrollLeft <= 1;
		};
		const observer = new ResizeObserver(([entry]) => {
			availableWidth = Math.floor(entry.contentRect.width);
			measured = true;
			alignCurrent();
		});
		observer.observe(node);
		node.addEventListener("scroll", onScroll, { passive: true });
		alignCurrent();
		return {
			destroy() {
				cancelAnimationFrame(frame);
				observer.disconnect();
				node.removeEventListener("scroll", onScroll);
			}
		};
	};

	let selected = $state<number | null>(null);
	const activeMonth = $derived(selected ?? CURRENT_MONTH);
	let shown = $state<number | null>(null);
	const select = (monthIndex: number) => {
		selected = selected === monthIndex ? null : monthIndex;
		if (selected !== null) shown = selected;
	};
	let focus = $state<{ metric: ActivityMetric } | null>(null);
	const openPoint = (monthIndex: number, metric: ActivityMetric) => {
		selected = monthIndex;
		shown = monthIndex;
		focus = { metric };
	};

	let hoveredMetric = $state<ActivityMetric | null>(null);
</script>

<section class="space-y-xs">
	<h2 class="px-xs typography-paragraph-regular font-medium">Activity</h2>
	{#if activity.months.length === 0}
		<EmptyState message="This user does not have any activity yet." />
	{:else}
		<div>
			<div
				use:viewport
				class="rounded-md border border-border-default transition-[border-radius] duration-250 ease-out-strong {selected ===
				null
					? ''
					: 'rounded-b-none'} {measured ? 'overflow-x-auto' : 'overflow-hidden'}"
			>
				<div
					class="relative bg-background-default"
					style={`width:${layout.width}px;height:${layout.height}px`}
				>
					<div
						class="absolute top-0 right-0 h-full bg-background-subtle transition-opacity duration-150 ease-out {activeMonth ===
						CURRENT_MONTH
							? 'opacity-100'
							: 'opacity-0'}"
						style={`width:${layout.columns.at(-1)!.width}px`}
					></div>
					<svg
						class="pointer-events-none absolute inset-0 z-1 size-full"
						viewBox={`0 0 ${layout.width} ${layout.height}`}
						fill="none"
						aria-hidden="true"
					>
						{#each metrics as metric (metric.key)}
							<path
								d={layout.paths[metric.key]}
								class="stroke-foreground-subtle transition-[stroke-opacity] duration-200 ease-out"
								stroke-width="1"
								stroke-opacity={hoveredMetric === null
									? 0.25
									: hoveredMetric === metric.key
										? 0.9
										: 0.08}
								data-line={metric.key}
							/>
						{/each}
					</svg>

					{#each months as month, monthIndex (month.monthsAgo)}
						{@const column = layout.columns[monthIndex]}
						{@const active = activeMonth === monthIndex}
						<div class="group/month contents">
							<button
								type="button"
								class="absolute top-0 h-full cursor-pointer transition-[background-color] duration-150 group-hover/month:bg-background-subtle {selected ===
								monthIndex
									? 'bg-background-subtle'
									: ''} {column.divider ? 'border-l border-border-default' : ''}"
								style={`left:${column.left}px;width:${column.width}px`}
								aria-label={`${monthName(month.monthsAgo)} activity`}
								aria-pressed={selected === monthIndex}
								aria-controls={panelId}
								onclick={() => select(monthIndex)}
							>
								<span
									class="absolute bottom-2 left-2 rounded-md border px-xs py-3xs typography-paragraph-regular transition-colors duration-150 {active
										? 'border-border-subtle bg-background-default text-foreground-default'
										: 'border-transparent text-foreground-muted'}"
								>
									{monthName(month.monthsAgo)}
								</span>
							</button>

							{#each metrics as metric (metric.key)}
								{@const Icon = metric.icon}
								{@const point = layout.points[metric.key][monthIndex]}
								{@const current = monthIndex === CURRENT_MONTH}
								<div
									class={[
										"absolute z-10 flex h-7 -translate-y-1/2 cursor-pointer items-center rounded-md px-2xs py-3xs typography-paragraph-regular whitespace-nowrap transition-colors duration-150 ease-out select-none hover:z-20",
										active
											? "bg-background-subtle shadow-[0_0_var(--spacing-xs)_var(--spacing-2xs)_var(--color-background-subtle)]"
											: "bg-background-default shadow-[0_0_var(--spacing-xs)_var(--spacing-2xs)_var(--color-background-default)] group-hover/month:bg-background-subtle group-hover/month:shadow-[0_0_var(--spacing-xs)_var(--spacing-2xs)_var(--color-background-subtle)]",
										current && !active
											? "text-foreground-muted"
											: "text-foreground-default"
									]}
									style={`left:${point.x}px;top:${point.y}px`}
									data-metric={metric.key}
									data-month={monthIndex}
									role="presentation"
									onpointerenter={() => (hoveredMetric = metric.key)}
									onpointerleave={() => (hoveredMetric = null)}
									onclick={() => openPoint(monthIndex, metric.key)}
								>
									<Icon class="size-3.5 shrink-0" aria-hidden="true" />
									<span class="pl-xs whitespace-pre"
										>{formatCount(point.value)}{current
											? ` ${nameOf(point.value, metric)}`
											: ""}</span
									>
								</div>
							{/each}
						</div>
					{/each}
				</div>
			</div>
			<ActivityMonthPanel
				id={panelId}
				month={shown === null ? null : months[shown]}
				open={selected !== null}
				{focus}
			/>
		</div>
		{#if activity.truncated}
			<p class="px-xs typography-paragraph-small text-foreground-subtle">
				Some older activity is not shown.
			</p>
		{/if}
	{/if}
</section>
