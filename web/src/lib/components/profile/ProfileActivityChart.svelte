<script lang="ts">
	import type { Action } from "svelte/action";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { SvelteDate } from "svelte/reactivity";
	import ArrowDownRight from "$icon/arrow-down-right";
	import ArrowUpRight from "$icon/arrow-up-right";
	import BookPlus from "$icon/book-plus";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import { formatCount } from "$lib/format";
	import {
		ACTIVITY_METRICS,
		layoutActivityChart,
		type ActivityMetric
	} from "$lib/components/profile/profileActivityChart";
	import type { ProfileActivityData, ProfileActivityMonth } from "$lib/components/profile/types";

	type Icon = Component<SvelteHTMLElements["svg"]>;

	let { activity }: { activity: ProfileActivityData } = $props();

	const emptyMonth = (monthsAgo: number): ProfileActivityMonth => ({
		monthsAgo,
		commits: 0,
		repos: [],
		issues: [],
		pulls: []
	});
	const months = $derived(
		Array.from({ length: 6 }, (_, index) => {
			const monthsAgo = 5 - index;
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
		value === 1 ? metric.singular : metric.label;
	const values = $derived(
		Object.fromEntries(
			ACTIVITY_METRICS.map((metric) => [
				metric,
				months.map((month) => valueOf(month, metric))
			])
		) as Record<ActivityMetric, number[]>
	);

	let availableWidth = $state(988);
	let armed = $state(false);
	let revealed = $state(false);
	const layout = $derived(layoutActivityChart(values, availableWidth));
	const viewport: Action<HTMLDivElement> = (node) => {
		let followsCurrent = true;
		let frame = 0;
		armed = true;
		const inView = new IntersectionObserver(
			(entries) => {
				if (!entries.some((entry) => entry.isIntersecting)) return;
				revealed = true;
				inView.disconnect();
			},
			{ threshold: 0.4 }
		);
		inView.observe(node);
		const alignCurrent = () => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				if (followsCurrent) node.scrollLeft = node.scrollWidth - node.clientWidth;
			});
		};
		const onScroll = () => {
			followsCurrent = node.scrollWidth - node.clientWidth - node.scrollLeft <= 1;
		};
		const observer = new ResizeObserver(() => {
			availableWidth = node.clientWidth;
			alignCurrent();
		});
		observer.observe(node);
		node.addEventListener("scroll", onScroll, { passive: true });
		alignCurrent();
		return {
			destroy() {
				cancelAnimationFrame(frame);
				observer.disconnect();
				inView.disconnect();
				node.removeEventListener("scroll", onScroll);
			}
		};
	};
</script>

<section class="space-y-2">
	<h2 class="px-2 typography-paragraph-regular font-medium">Activity</h2>
	{#if activity.months.length === 0}
		<EmptyState message="This user does not have any activity yet." />
	{:else}
		<div use:viewport class="overflow-x-auto rounded-sm border border-border-default">
			<div
				class="relative bg-background-default"
				style={`width:${layout.width}px;height:${layout.height}px`}
				data-armed={armed || undefined}
				data-revealed={revealed || undefined}
			>
				<div
					class="absolute top-0 right-0 h-full bg-background-subtle"
					style={`width:${layout.columns.at(-1)!.width}px`}
				></div>
				<svg
					class="chart-lines pointer-events-none absolute inset-0 size-full opacity-25"
					viewBox={`0 0 ${layout.width} ${layout.height}`}
					fill="none"
					aria-hidden="true"
				>
					{#each metrics as metric (metric.key)}
						{#each layout.segments[metric.key] as segment, index (index)}
							<path
								d={segment.d}
								class={segment.rising
									? "stroke-foreground-success"
									: "stroke-foreground-danger"}
								stroke-width="1"
							/>
						{/each}
					{/each}
				</svg>

				{#each months as month, monthIndex (month.monthsAgo)}
					{@const column = layout.columns[monthIndex]}
					<div
						class="absolute top-0 h-full {column.divider
							? 'border-l border-border-default'
							: ''}"
						style={`left:${column.left}px;width:${column.width}px`}
					>
						<span
							class="chart-month absolute bottom-2 left-2 rounded-sm px-2 py-0.5 typography-paragraph-regular {monthIndex ===
							5
								? 'border border-border-subtle bg-background-default text-foreground-default'
								: 'text-foreground-muted'}"
						>
							{monthName(month.monthsAgo)}
						</span>
					</div>

					{#each metrics as metric (metric.key)}
						{@const Icon = metric.icon}
						{@const point = layout.points[metric.key][monthIndex]}
						{@const previous =
							monthIndex > 0 ? layout.points[metric.key][monthIndex - 1] : null}
						{@const rising = previous === null || point.value >= previous.value}
						{@const current = monthIndex === 5}
						<div
							class="chart-stat group/stat absolute z-10 flex h-7 -translate-y-1/2 items-center gap-2 rounded-sm px-1 py-0.5 typography-paragraph-regular transition-colors duration-150 ease-out hover:z-20 {current
								? 'bg-background-subtle text-foreground-default'
								: 'bg-background-default text-foreground-muted hover:text-foreground-default'}"
							style={`left:${point.x}px;top:${point.y}px;animation-delay:${80 + point.rank * 70}ms`}
							data-metric={metric.key}
							data-month={monthIndex}
						>
							<Icon class="size-3.5 shrink-0" aria-hidden="true" />
							<span class="flex items-center whitespace-nowrap">
								{formatCount(point.value)}
								<span
									class="grid transition-[grid-template-columns] duration-200 ease-[cubic-bezier(0.23,1,0.32,1)] motion-reduce:transition-none {current
										? 'grid-cols-[1fr]'
										: 'grid-cols-[0fr] group-hover/stat:grid-cols-[1fr]'}"
								>
									<span
										class="overflow-hidden whitespace-pre transition-opacity duration-150 ease-out motion-reduce:transition-none {current
											? ''
											: 'opacity-0 group-hover/stat:opacity-100'}"
									>
										{` ${nameOf(point.value, metric)}`}
									</span>
								</span>
							</span>
							{#if rising}
								<ArrowUpRight
									class="size-3 transition-colors duration-150 ease-out {current
										? 'text-foreground-success'
										: 'group-hover/stat:text-foreground-success'}"
									aria-hidden="true"
								/>
							{:else}
								<ArrowDownRight
									class="size-3 transition-colors duration-150 ease-out {current
										? 'text-foreground-danger'
										: 'group-hover/stat:text-foreground-danger'}"
									aria-hidden="true"
								/>
							{/if}
						</div>
					{/each}
				{/each}
			</div>
		</div>
		{#if activity.truncated}
			<p class="px-2 typography-paragraph-small text-foreground-subtle">
				Some older activity is not shown.
			</p>
		{/if}
	{/if}
</section>

<style>
	@keyframes chart-unveil {
		from {
			mask-position: 100% 0;
		}
		to {
			mask-position: 0% 0;
		}
	}

	@keyframes chart-stat-in {
		from {
			opacity: 0;
			transform: translateY(4px);
		}
		to {
			opacity: 1;
			transform: translateY(0);
		}
	}

	@keyframes chart-fade-in {
		from {
			opacity: 0;
		}
		to {
			opacity: 1;
		}
	}

	[data-armed] .chart-lines {
		mask-image: linear-gradient(to right, black 0 25%, transparent 54%);
		mask-size: 200% 100%;
		mask-repeat: no-repeat;
		mask-position: 100% 0;
	}

	[data-armed] .chart-stat,
	[data-armed] .chart-month {
		opacity: 0;
	}

	[data-revealed] .chart-lines {
		animation: chart-unveil 2000ms ease-out both;
	}

	[data-revealed] .chart-stat {
		animation: chart-stat-in 220ms ease-out both;
	}

	[data-revealed] .chart-month {
		animation: chart-fade-in 200ms ease-out 440ms both;
	}

	@media (prefers-reduced-motion: reduce) {
		[data-armed] .chart-lines {
			mask-image: none;
		}

		[data-revealed] .chart-lines,
		[data-revealed] .chart-stat,
		[data-revealed] .chart-month {
			animation: chart-fade-in 200ms ease-out both;
			animation-delay: 0ms;
		}
	}
</style>
