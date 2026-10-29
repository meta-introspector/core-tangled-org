<script lang="ts">
	import type { Action } from "svelte/action";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import BookPlus from "$icon/book-plus";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { formatCount, pluralize } from "#lib/format.ts";
	import {
		layoutPunchcard,
		punchcardMonths
	} from "#lib/components/profile/profileActivityPunchcard.ts";
	import type {
		ProfileActivityData,
		ProfileActivityDay,
		ProfileActivityMonth
	} from "#lib/components/profile/types.ts";

	type Metric = keyof Omit<ProfileActivityDay, "day">;

	let { activity, now = new Date() }: { activity: ProfileActivityData; now?: Date } = $props();

	const metrics: {
		key: Metric;
		singular: string;
		label: string;
		icon: Component<SvelteHTMLElements["svg"]>;
	}[] = [
		{ key: "commits", singular: "commit", label: "commits", icon: GitCommit },
		{ key: "pulls", singular: "pull request", label: "pull requests", icon: GitPullRequest },
		{ key: "issues", singular: "issue", label: "issues", icon: CircleDot },
		{ key: "repos", singular: "new repository", label: "new repositories", icon: BookPlus }
	];

	const months = $derived(punchcardMonths(activity, now));
	const current = $derived(months.length - 1);

	let availableWidth = $state(982);
	let measured = $state(false);
	const layout = $derived(layoutPunchcard(months, availableWidth));
	const viewport: Action<HTMLDivElement> = (node) => {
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

	const monthFormat = new Intl.DateTimeFormat("en", { month: "long", timeZone: "UTC" });
	const weekdayFormat = new Intl.DateTimeFormat("en", { weekday: "long", timeZone: "UTC" });
	const ordinalRules = new Intl.PluralRules("en", { type: "ordinal" });
	const ordinalSuffix: Record<Intl.LDMLPluralRule, string> = {
		zero: "th",
		one: "st",
		two: "nd",
		few: "rd",
		many: "th",
		other: "th"
	};
	const dayLabel = (date: Date) => {
		const day = date.getUTCDate();
		return `${weekdayFormat.format(date)} ${day}${ordinalSuffix[ordinalRules.select(day)]}`;
	};
	const monthSummary = (monthsAgo: number) => {
		const month = activity.months.find((each) => each.monthsAgo === monthsAgo);
		const totals = metrics
			.map((metric) => ({ metric, value: month ? totalOf(month, metric.key) : 0 }))
			.filter(({ value }) => value > 0)
			.map(({ metric, value }) => pluralize(value, metric.singular, metric.label));
		return totals.length > 0 ? totals.join(", ") : "No activity";
	};
	const totalOf = (month: ProfileActivityMonth, key: Metric) =>
		key === "commits" ? month.commits : month[key].length;

	let hoveredMonth = $state<number | null>(null);
	let hoveredDot = $state<{ month: number; day: number } | null>(null);
</script>

<ul class="sr-only">
	{#each months as month (month.monthsAgo)}
		<li>{monthFormat.format(month.start)}: {monthSummary(month.monthsAgo)}</li>
	{/each}
</ul>
<div
	use:viewport
	aria-hidden="true"
	class="rounded-md border border-border-default {measured
		? 'overflow-x-auto'
		: 'overflow-hidden'}"
>
	<div
		class="relative bg-background-default"
		style={`width:${layout.width}px;height:${layout.height}px`}
	>
		<div
			class="absolute top-0 right-0 h-full bg-background-subtle"
			style={`width:${layout.columns[current].width}px`}
		></div>

		{#each months as month, monthIndex (month.monthsAgo)}
			{@const column = layout.columns[monthIndex]}
			<div
				class="absolute top-0 h-full transition-colors duration-150 ease-out {hoveredMonth ===
					monthIndex && monthIndex !== current
					? 'bg-background-subtle/50'
					: ''}"
				style={`left:${column.left}px;width:${column.width}px`}
				data-month={monthIndex}
			>
				{#if column.divider}
					<div class="absolute inset-y-0 left-0 w-px bg-border-default"></div>
				{/if}
				<span
					class="absolute bottom-2 left-2 cursor-default rounded-md px-xs py-3xs typography-paragraph-regular transition-colors duration-150 ease-out {monthIndex ===
					current
						? 'border border-border-subtle bg-background-default text-foreground-default'
						: hoveredMonth === monthIndex
							? 'text-foreground-default'
							: 'text-foreground-muted'}"
				>
					{monthFormat.format(month.start)}
				</span>
			</div>
		{/each}

		<svg
			class="pointer-events-none absolute inset-0 size-full"
			viewBox={`0 0 ${layout.width} ${layout.height}`}
		>
			{#each layout.dots as monthDots, monthIndex (months[monthIndex].monthsAgo)}
				<g
					class="transition-opacity duration-200 ease-out"
					opacity={hoveredMonth === null || hoveredMonth === monthIndex ? 1 : 0.45}
				>
					{#each monthDots as dot, dayIndex (dot.day.date.getTime())}
						<circle
							class="dot"
							class:hovered={hoveredDot?.month === monthIndex &&
								hoveredDot.day === dayIndex}
							cx={dot.cx}
							cy={dot.cy}
							r={dot.r}
							fill={dot.active
								? "var(--color-foreground-success)"
								: "var(--color-foreground-default)"}
							fill-opacity={dot.opacity}
							data-day={dot.day.date.toISOString().slice(0, 10)}
						/>
					{/each}
				</g>
			{/each}
		</svg>

		{#each layout.dots as monthDots, monthIndex (months[monthIndex].monthsAgo)}
			{@const column = layout.columns[monthIndex]}
			<div
				role="presentation"
				class="absolute top-0 h-full"
				style={`left:${column.left}px;width:${column.width}px`}
				onpointerenter={() => (hoveredMonth = monthIndex)}
				onpointerleave={() => (hoveredMonth = null)}
			>
				{#each monthDots as dot, dayIndex (dot.day.date.getTime())}
					{#if dot.active}
						{#snippet tip()}
							<span class="flex flex-col gap-3xs">
								<span class="font-medium">{dayLabel(dot.day.date)}</span>
								<span class="flex items-center gap-sm tabular-nums">
									{#each metrics as metric (metric.key)}
										{@const value = dot.day[metric.key]}
										{@const Icon = metric.icon}
										{#if value > 0}
											<span class="flex items-center gap-3xs">
												<Icon class="size-3.5" aria-hidden="true" />
												{formatCount(value)}
											</span>
										{/if}
									{/each}
								</span>
							</span>
						{/snippet}
						<div
							class="absolute"
							style={`left:${dot.cx - column.left - dot.hit}px;top:${dot.cy - dot.hit}px`}
						>
							<Tooltip content={tip} group>
								<span
									role="presentation"
									class="block"
									style={`width:${dot.hit * 2}px;height:${dot.hit * 2}px`}
									data-day={dot.day.date.toISOString().slice(0, 10)}
									onpointerenter={() =>
										(hoveredDot = { month: monthIndex, day: dayIndex })}
									onpointerleave={() => (hoveredDot = null)}
								></span>
							</Tooltip>
						</div>
					{/if}
				{/each}
			</div>
		{/each}
	</div>
</div>

<style>
	.dot {
		transform-box: fill-box;
		transform-origin: center;
		transition: scale 260ms var(--ease-out-strong);
	}
	.dot.hovered {
		scale: 1.4;
	}
	@media (prefers-reduced-motion: reduce) {
		.dot {
			transition: none;
		}
	}
</style>
