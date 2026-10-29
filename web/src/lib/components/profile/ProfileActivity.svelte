<script lang="ts">
	import ChartSpline from "$icon/chart-spline";
	import Grip from "$icon/grip";
	import { prefersReducedMotion } from "svelte/motion";
	import type { TransitionConfig } from "svelte/transition";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ProfileActivityChart from "#lib/components/profile/ProfileActivityChart.svelte";
	import ProfileActivityPunchcard from "#lib/components/profile/ProfileActivityPunchcard.svelte";
	import {
		activityView,
		chooseActivityView,
		restoreActivityView,
		type ActivityView
	} from "#lib/components/profile/activityView.svelte.ts";
	import { PUNCHCARD_HEIGHT } from "#lib/components/profile/profileActivityPunchcard.ts";
	import type { ProfileActivityData } from "#lib/components/profile/types.ts";
	import { RAIL_DURATION, railEasing } from "#lib/motion/spring.ts";

	let { activity, now }: { activity: ProfileActivityData; now?: Date } = $props();

	$effect(restoreActivityView);

	const slide = (_: Element, view: ActivityView): TransitionConfig => {
		if (!activityView.animated) return { duration: 0 };
		const side = view === "chart" ? -1 : 1;
		return prefersReducedMotion.current
			? { duration: 150, css: (t) => `opacity: ${t}` }
			: {
					duration: RAIL_DURATION,
					easing: railEasing,
					css: (_, u) => `translate: ${side * u * 100}% 0`
				};
	};
</script>

<section class="space-y-xs">
	<div class="flex items-center justify-between gap-sm">
		<h2 class="px-xs typography-paragraph-regular font-medium">Activity</h2>
		{#if activity.months.length > 0}
			<SegmentedControl
				bind:value={() => activityView.current, chooseActivityView}
				label="Activity view"
			>
				<Segment value="chart" size="small" icon={ChartSpline}>Chart</Segment>
				<Segment value="punchcard" size="small" icon={Grip}>Punchcard</Segment>
			</SegmentedControl>
		{/if}
	</div>
	{#if activity.months.length === 0}
		<div style={`height:${PUNCHCARD_HEIGHT + 2}px`}>
			<EmptyState message="This user does not have any activity yet." class="h-full" />
		</div>
	{:else}
		<div class="grid overflow-clip">
			{#if activityView.current === "chart"}
				<div class="min-w-0 [grid-area:1/1]" transition:slide={"chart"}>
					<ProfileActivityChart {activity} />
				</div>
			{:else}
				<div class="min-w-0 [grid-area:1/1]" transition:slide={"punchcard"}>
					<ProfileActivityPunchcard {activity} {now} />
				</div>
			{/if}
		</div>
	{/if}
</section>
