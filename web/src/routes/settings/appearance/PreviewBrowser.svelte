<script lang="ts">
	import { untrack, type Snippet } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import LayoutDashboard from "$icon/layout-dashboard";
	import BookMarked from "$icon/book-marked";
	import CircleDot from "$icon/circle-dot";
	import GitPullRequest from "$icon/git-pull-request";
	import UserRound from "$icon/user-round";
	import Globe from "$icon/globe";
	import {
		pageChoices,
		previewPages,
		type PreviewPage
	} from "#routes/settings/appearance/previewPages.ts";

	let { view = $bindable(), children }: { view: PreviewPage; children: Snippet } = $props();
	const panelId = $props.id();
	let tablist = $state<HTMLDivElement>();
	let plate = $state<{ left: number; width: number }>();
	let sliding = $state(false);
	let pointerSelection: PreviewPage | undefined;
	const icons = {
		dashboard: LayoutDashboard,
		repository: BookMarked,
		issue: CircleDot,
		pull: GitPullRequest,
		profile: UserRound
	};

	function positionPlate(animate: boolean) {
		const tab = tablist?.querySelector<HTMLButtonElement>('[aria-selected="true"]');
		if (!tab?.offsetWidth) return;
		const left = tab.offsetLeft;
		const width = tab.offsetWidth;
		if (plate?.left === left && plate.width === width) return;
		sliding = animate;
		plate = { left, width };
	}

	$effect(() => {
		const animate = pointerSelection === view;
		pointerSelection = undefined;
		if (tablist) untrack(() => positionPlate(animate));
	});

	$effect(() => {
		if (!tablist) return;
		const observer = new ResizeObserver(() => positionPlate(false));
		observer.observe(tablist);
		for (const tab of tablist.querySelectorAll('[role="tab"]')) observer.observe(tab);
		return () => observer.disconnect();
	});

	function onkeydown(event: KeyboardEvent & { currentTarget: HTMLButtonElement }) {
		const list = event.currentTarget.parentElement;
		if (!list) return;
		const tabs = [...list.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
		const index = tabs.indexOf(event.currentTarget);
		const direction = getComputedStyle(list).direction === "rtl" ? -1 : 1;
		const target = {
			ArrowRight: index + direction,
			ArrowLeft: index - direction,
			Home: 0,
			End: tabs.length - 1
		}[event.key];
		if (target === undefined) return;
		event.preventDefault();
		const next = (target + tabs.length) % tabs.length;
		pointerSelection = undefined;
		sliding = false;
		view = pageChoices[next];
		tabs[next].focus();
	}
</script>

<div
	class="@container/browser flex min-h-0 flex-1 flex-col overflow-hidden rounded-md border border-border-default bg-background-default"
>
	<div
		class="flex shrink-0 items-center gap-xs bg-background-inset px-xs @min-narrow/browser:gap-md @min-narrow/browser:px-sm"
	>
		<div class="flex shrink-0 items-center gap-2xs" aria-hidden="true">
			<span
				class="stoplight size-3 rounded-full"
				style:--fill-top="#fc6e65"
				style:--fill-bottom="#f48880"
			></span>
			<span
				class="stoplight size-3 rounded-full"
				style:--fill-top="#fbb928"
				style:--fill-bottom="#fed141"
			></span>
			<span
				class="stoplight size-3 rounded-full"
				style:--fill-top="#62ce2d"
				style:--fill-bottom="#96d874"
			></span>
		</div>
		<div
			bind:this={tablist}
			role="tablist"
			aria-label="Preview page"
			class="relative isolate flex min-w-0 flex-1 items-end gap-3xs pt-2xs @min-narrow/browser:gap-2xs"
		>
			<span
				aria-hidden="true"
				class={[
					"pointer-events-none absolute top-2xs bottom-0 left-0 rounded-t-md bg-background-subtle dark:bg-background-muted",
					sliding &&
						"motion-safe:transition-[translate,width] motion-safe:duration-200 motion-safe:ease-out-strong"
				]}
				style:translate={`${plate?.left ?? 0}px`}
				style:width={`${plate?.width ?? 0}px`}
				ontransitionend={(event) => {
					if (!event.currentTarget.getAnimations().length) sliding = false;
				}}
			></span>
			{#each pageChoices as page (page)}
				{@const active = view === page}
				{@const Icon = icons[page]}
				<button
					id={`${panelId}-${page}`}
					type="button"
					role="tab"
					aria-controls={panelId}
					aria-selected={active}
					tabindex={active ? 0 : -1}
					class={[
						"relative flex min-h-7 min-w-0 cursor-pointer items-center gap-1.5 rounded-t-md px-1.5 typography-paragraph-small whitespace-nowrap transition-[background-color,color] duration-125 ease-linear focus-visible:z-10 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-border-focus @min-[38rem]/browser:px-xs",
						active
							? "text-foreground-default forced-colors:underline"
							: "text-foreground-muted hover:bg-[color-mix(in_srgb,var(--color-background-muted),var(--color-background-strong))] hover:text-foreground-default",
						active && !plate && "bg-background-subtle dark:bg-background-muted",
						sliding &&
							"motion-safe:duration-[125ms,150ms] motion-safe:ease-[linear,var(--ease-out-strong)]"
					]}
					onclick={(event) => {
						if (page === view) return;
						sliding =
							event.detail > 0 &&
							plate !== undefined &&
							!prefersReducedMotion.current;
						pointerSelection = sliding ? page : undefined;
						view = page;
					}}
					{onkeydown}
				>
					<Icon class="size-3.5 shrink-0" aria-hidden="true" />
					<span
						class={[
							"min-w-0 overflow-hidden",
							!active && "@max-[38rem]/browser:sr-only"
						]}
					>
						<span
							class={[
								"block truncate",
								!active &&
									"@max-[38rem]/browser:-translate-x-1 @max-[38rem]/browser:opacity-0 @max-[38rem]/browser:rtl:translate-x-1",
								sliding &&
									"motion-safe:@max-[38rem]/browser:transition-[opacity,translate] motion-safe:@max-[38rem]/browser:duration-150 motion-safe:@max-[38rem]/browser:ease-out-strong"
							]}
						>
							{previewPages[page].label}
						</span>
					</span>
				</button>
			{/each}
		</div>
	</div>
	<div
		class="flex shrink-0 items-center border-b border-border-default bg-background-subtle px-xs py-2xs dark:border-border-strong/50 dark:bg-background-muted"
	>
		<div
			class="flex min-h-6 min-w-0 flex-1 items-center gap-1.5 rounded-full bg-background-inset px-xs text-foreground-muted"
		>
			<Globe class="size-3.5 shrink-0" aria-hidden="true" />
			<div class="min-w-0 truncate typography-paragraph-small">
				<span class="sr-only">Preview address </span>
				<span class="text-foreground-default">tangled.org</span>{previewPages[view].path}
			</div>
		</div>
	</div>
	<div
		id={panelId}
		role="tabpanel"
		aria-labelledby={`${panelId}-${view}`}
		class="flex min-h-0 flex-1 flex-col"
	>
		{@render children()}
	</div>
</div>

<style>
	.stoplight {
		background: linear-gradient(var(--fill-top), var(--fill-bottom));
		box-shadow: inset 0 0 0 0.5px color-mix(in srgb, var(--fill-top) 72%, black);
	}
</style>
