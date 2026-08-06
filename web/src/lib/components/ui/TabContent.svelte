<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	// tune the feel here: the exit duration is also latency, since the swap is held
	// open for it, and a hovered tab has usually preloaded by the time you click
	const DISTANCE = 4;
	const OUT_DURATION = 75;
	const OUT_EASE = "ease-in";
	const IN_DURATION = 75;
	const IN_EASE = "ease-out";

	export const tabContent = tv({
		// the content travels sideways, so its overflow has to go somewhere. `clip`
		// rather than `hidden` because clip doesn't make a scroll container, which
		// keeps the vertical axis visible and leaves `sticky` children inside alone
		base: "overflow-x-clip"
	});

	export type TabContentVariants = VariantProps<typeof tabContent>;
</script>

<script lang="ts">
	import { beforeNavigate, onNavigate } from "$app/navigation";
	import { navigating } from "$app/state";
	import { tick, type Snippet } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { resolveTabs, tabForUrl, type TabDef } from "./Tabs.svelte";

	interface Props {
		/** the same defs the matching <Tabs> gets, so the content and the plate agree on where a click lands */
		tabs: TabDef[];
		/** id of the tab whose content is on screen */
		active: string;
		/** travel up and down instead of side to side, to echo a vertical bar's plate */
		vertical?: boolean;
		class?: string;
		children: Snippet;
	}

	let { tabs: defs, active, vertical = false, class: className, children }: Props = $props();

	const items = $derived(resolveTabs(defs));

	// which tab a pending navigation is headed for, matched the same way the plate
	// matches it — so a move deeper inside the same tab (an issue, a file, a
	// settings subpage) resolves to `active` and never animates
	const pending = $derived(navigating.to ? tabForUrl(items, navigating.to.url) : undefined);
	const leaving = $derived(
		!prefersReducedMotion.current && pending !== undefined && pending !== active
	);

	// +1 heading right along the bar, -1 heading left, so the content leaves the
	// same way the plate behind the tabs is travelling
	const away = $derived.by(() => {
		if (!leaving) return 1;
		const from = items.findIndex((item) => item.id === active);
		const to = items.findIndex((item) => item.id === pending);
		return to > from ? 1 : -1;
	});

	// the direction the arriving content comes in from, held only for as long as the
	// entrance lasts: content that mounts outside a tab switch — an issue opening,
	// a file being browsed — must not inherit the keyframes and animate too
	let entering = $state(0);
	let settle: ReturnType<typeof setTimeout>;

	// the exit starts the moment you click, but onNavigate only runs once the route's
	// data has landed, so measuring from here lets the hold below give a preloaded
	// tab a real exit while charging a slow one nothing extra
	let leftAt = 0;
	beforeNavigate(() => {
		leftAt = performance.now();
	});

	onNavigate(() => {
		if (!leaving) return;
		const direction = away;
		const remaining = Math.max(0, OUT_DURATION - (performance.now() - leftAt));
		return new Promise<void>((done) =>
			setTimeout(async () => {
				entering = direction;
				clearTimeout(settle);
				settle = setTimeout(() => (entering = 0), IN_DURATION);
				// the keyframes have to be on the region before SvelteKit swaps the
				// content in, or the arriving content paints one frame at full opacity
				await tick();
				done();
			}, remaining)
		);
	});

	const travel = (offset: number) => (vertical ? `0 ${offset}px` : `${offset}px`);

	// every property is declared on every render, idle values included. a region
	// nested inside another one — the repository settings sub-nav sits inside the
	// repository tabs — would otherwise inherit the outer region's travel and move
	// twice: once because the card body it lives in is moving, once on its own
	const motion = $derived(
		[
			`--tab-out-duration: ${OUT_DURATION}ms`,
			`--tab-out-ease: ${OUT_EASE}`,
			`--tab-in-duration: ${IN_DURATION}ms`,
			`--tab-in-ease: ${IN_EASE}`,
			`--tab-shift: ${leaving ? travel(away * -DISTANCE) : "0"}`,
			`--tab-fade: ${leaving ? 0 : 1}`,
			`--tab-from: ${entering ? travel(entering * DISTANCE) : "0"}`,
			`--tab-enter: ${entering ? "tab-in" : "none"}`
		].join("; ")
	);
</script>

<div class={tabContent({ class: className })} style={motion} data-tab-motion>
	{@render children()}
</div>
