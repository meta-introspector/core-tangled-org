<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const tooltip = tv({
		slots: {
			// the wrapper is the anchor. it must match the size of its child, so the tooltip
			// aligns with the trigger and not with a full-width box around it
			wrapper: "inline-flex",
			// overflow-visible cancels the UA stylesheet's `overflow: auto` rule on `[popover]`.
			// without it, the padding box of the bubble would clip the arrow
			bubble: "tooltip-bubble fixed z-50 m-0 w-max max-w-64 overflow-visible rounded-sm bg-background-emphasis px-2 pt-1.5 pb-1 typography-paragraph-small text-foreground-inverted shadow-regular"
		},
		variants: {
			side: {
				top: {},
				right: {},
				bottom: {},
				left: {}
			}
		},
		defaultVariants: {
			side: "top"
		}
	});

	export type TooltipVariants = VariantProps<typeof tooltip>;

	// a pointer that moves to a second trigger must swap the tooltips, not stack them.
	// `popover="hint"` does this natively, but browser support is not sufficient yet, so
	// this module keeps one open tooltip in a module-level variable, as Dropdown does for
	// its groups.
	let openTooltip: (() => void) | undefined;

	// after a tooltip opens, a move to a neighboring trigger inside this window opens
	// instantly. without this, a toolbar of icon buttons would seem defective, because
	// each move would wait for the delay again.
	const SKIP_DELAY = 300;
	let lastHiddenAt = 0;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import { onMount } from "svelte";

	interface Props {
		content: string | Snippet;
		side?: TooltipVariants["side"];
		/** the delay in milliseconds before the tooltip opens on hover. Keyboard focus opens
		 *  it immediately. */
		delay?: number;
		/** deactivates the tooltip fully. Use it when the label is useful in only some
		 *  states of the component. */
		disabled?: boolean;
		/** two-way. set it to control the tooltip yourself, for example to show a temporary
		 *  message such as "Copied!". */
		open?: boolean;
		arrow?: boolean;
		id?: string;
		class?: string;
		bubbleClass?: string;
		children: Snippet;
	}

	let {
		content,
		side = "top",
		delay = 300,
		disabled = false,
		open = $bindable(false),
		arrow = true,
		id,
		class: className,
		bubbleClass,
		children
	}: Props = $props();

	const classes = $derived(tooltip({ side }));
	const fallbackId = $props.id();
	const bubbleId = $derived(id ?? fallbackId);
	// anchor-name must be a custom ident, and no two instances can share the same value.
	// because of this, it cannot be in the stylesheet, so the code gets it from the same
	// id that identifies the bubble
	const anchorName = $derived(`--tooltip-${bubbleId.replace(/[^a-zA-Z0-9_-]/g, "-")}`);

	let wrapperEl = $state<HTMLElement>();
	let bubbleEl = $state<HTMLElement>();
	let timer: ReturnType<typeof setTimeout> | undefined;

	// the arrow cannot use `side` alone, because position-try flips the bubble to the
	// opposite edge without a change to any attribute. a preference of "top" can put the
	// bubble below the trigger, and then the arrow would no longer point at the trigger.
	// because of this, the code measures the edge where the bubble actually lands and the
	// arrow's offset along that edge. it gets the two values from the real geometry, not
	// from `side`. `measuredSide` stays undefined until the first measurement runs, so the
	// code uses `side` as the value until then
	let measuredSide = $state<TooltipVariants["side"] | undefined>();
	const resolvedSide = $derived(measuredSide ?? side);
	let arrowOffset = $state(0);

	// keeps the arrow clear of the bubble's rounded corners when the trigger is near one end
	const ARROW_INSET = 8;

	const measureArrow = () => {
		if (!arrow || !bubbleEl || !wrapperEl) return;
		const bubble = bubbleEl.getBoundingClientRect();
		const trigger = wrapperEl.getBoundingClientRect();
		if (bubble.width === 0) return;

		// only the axis of the preferred side can flip, so a single comparison finds the
		// resolved side
		const vertical = side === "top" || side === "bottom";
		measuredSide = vertical
			? bubble.top >= trigger.bottom - 1
				? "bottom"
				: "top"
			: bubble.left >= trigger.right - 1
				? "right"
				: "left";

		// the arrow centers on the trigger, not on the bubble. near the edge of the viewport,
		// the bubble moves laterally to stay in view, but the trigger does not move
		const along = vertical
			? trigger.left + trigger.width / 2 - bubble.left
			: trigger.top + trigger.height / 2 - bubble.top;
		const extent = vertical ? bubble.width : bubble.height;
		arrowOffset = Math.min(
			Math.max(along, ARROW_INSET),
			Math.max(extent - ARROW_INSET, ARROW_INSET)
		);
	};

	const cancel = () => {
		clearTimeout(timer);
		timer = undefined;
	};

	const show = () => {
		if (disabled) return;
		cancel();
		if (openTooltip && openTooltip !== hide) openTooltip();
		openTooltip = hide;
		bubbleEl?.showPopover();
	};

	const hide = () => {
		cancel();
		if (openTooltip === hide) openTooltip = undefined;
		bubbleEl?.hidePopover();
	};

	const scheduleShow = () => {
		if (disabled || open) return;
		const instant = delay === 0 || Date.now() - lastHiddenAt < SKIP_DELAY;
		if (instant) {
			show();
			return;
		}
		cancel();
		timer = setTimeout(show, delay);
	};

	const onPointerEnter = (event: PointerEvent) => {
		// touch has no hover state, so a tap would open the tooltip and prevent the usual
		// visual feedback for whatever the user tapped
		if (event.pointerType === "touch") return;
		scheduleShow();
	};

	const onFocusIn = () => {
		// focus has no delay, because aria-describedby only resolves while the bubble is in
		// the document. the bubble must be open by the time a keyboard user gets to the
		// trigger
		if (!disabled) show();
	};

	const onToggle = (event: Event) => {
		// SAFETY: bound to a [popover] element, whose toggle event is a ToggleEvent.
		const { newState } = event as ToggleEvent;
		open = newState === "open";
		if (!open) lastHiddenAt = Date.now();
	};

	$effect(() => {
		if (!bubbleEl) return;
		// keeps a consumer-driven `open` in sync with the popover. the two calls are no-ops
		// when the state already matches, so this cannot create a loop with onToggle
		if (open) bubbleEl.showPopover();
		else bubbleEl.hidePopover();
	});

	$effect(() => {
		if (disabled) hide();
	});

	// this effect is declared after the sync effect above, so the popover is already in the
	// document by the time this effect measures it. effects in the same flush run in the
	// order in which they are declared
	$effect(() => {
		if (!open) return;
		measureArrow();

		const onKeydown = (event: KeyboardEvent) => {
			if (event.key === "Escape") hide();
		};
		// the browser moves the bubble to follow its anchor on scroll, without extra code. but
		// a flip during a scroll would put the arrow on the incorrect edge, so the code
		// re-measures whenever the geometry can change
		document.addEventListener("keydown", onKeydown);
		document.addEventListener("scroll", measureArrow, { capture: true, passive: true });
		window.addEventListener("resize", measureArrow);
		return () => {
			document.removeEventListener("keydown", onKeydown);
			document.removeEventListener("scroll", measureArrow, { capture: true });
			window.removeEventListener("resize", measureArrow);
		};
	});

	onMount(() => {
		const wrapper = wrapperEl;
		if (!wrapper) return;

		// the handlers are on the wrapper, not in the markup. a span with pointer handlers in
		// the markup has no correct ARIA role for the a11y lint. the real interactive element
		// is the child from the consumer. pointerenter and pointerleave do not bubble, but
		// they do fire at the wrapper's own boundary, which encloses the trigger, so the
		// result is the same.
		wrapper.addEventListener("pointerenter", onPointerEnter);
		wrapper.addEventListener("pointerleave", hide);
		wrapper.addEventListener("focusin", onFocusIn);
		wrapper.addEventListener("focusout", hide);
		// a click shows that the user already acted. the label already served its purpose, so
		// the code hides the tooltip, because it would only block the view now.
		wrapper.addEventListener("click", hide);

		// aria-describedby must point at the interactive element inside, not at the wrapper
		// span, because AT ignores the wrapper span
		const target =
			wrapper.querySelector<HTMLElement>(
				'button, a[href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
			) ?? wrapper;
		const previous = target.getAttribute("aria-describedby");
		target.setAttribute("aria-describedby", previous ? `${previous} ${bubbleId}` : bubbleId);

		return () => {
			wrapper.removeEventListener("pointerenter", onPointerEnter);
			wrapper.removeEventListener("pointerleave", hide);
			wrapper.removeEventListener("focusin", onFocusIn);
			wrapper.removeEventListener("focusout", hide);
			wrapper.removeEventListener("click", hide);
			if (previous) target.setAttribute("aria-describedby", previous);
			else target.removeAttribute("aria-describedby");
			cancel();
			if (openTooltip === hide) openTooltip = undefined;
		};
	});
</script>

<span
	bind:this={wrapperEl}
	class={classes.wrapper({ class: className })}
	style="anchor-name: {anchorName}"
>
	{@render children()}
</span>

<div
	bind:this={bubbleEl}
	id={bubbleId}
	role="tooltip"
	popover="manual"
	data-side={side}
	data-resolved-side={resolvedSide}
	data-arrow={arrow || undefined}
	style="position-anchor: {anchorName}; --tooltip-arrow: {arrowOffset}px"
	class={classes.bubble({ class: bubbleClass })}
	ontoggle={onToggle}
>
	{#if typeof content === "string"}
		{content}
	{:else}
		{@render content()}
	{/if}
</div>

<style>
	/* anchor positioning became part of Baseline in early 2026. without it, the popover
	   falls back to the UA's centered position. Dropdown accepts the same trade-off already */
	@supports (position-area: bottom) and (position-try: flip-block) {
		.tooltip-bubble {
			/* margin sets the gap between the trigger and the bubble, because position-area
			   already controls inset */
			margin: 0.25rem;
			position-try: flip-block, flip-inline;
		}

		.tooltip-bubble[data-side="top"] {
			position-area: block-start;
		}

		.tooltip-bubble[data-side="bottom"] {
			position-area: block-end;
		}

		.tooltip-bubble[data-side="left"] {
			position-area: inline-start;
		}

		.tooltip-bubble[data-side="right"] {
			position-area: inline-end;
		}
	}

	/* the arrow fills the 0.25rem gap exactly, so its tip touches the edge of the trigger.
	   background-color: inherit keeps the arrow's color the same as a bubbleClass that
	   repaints the bubble. */
	.tooltip-bubble[data-arrow]::after {
		content: "";
		position: absolute;
		background-color: inherit;
	}

	.tooltip-bubble[data-arrow][data-resolved-side="top"]::after {
		top: 100%;
		left: var(--tooltip-arrow);
		width: 0.5rem;
		height: 0.25rem;
		translate: -50% 0;
		clip-path: polygon(50% 100%, 0 0, 100% 0);
	}

	.tooltip-bubble[data-arrow][data-resolved-side="bottom"]::after {
		bottom: 100%;
		left: var(--tooltip-arrow);
		width: 0.5rem;
		height: 0.25rem;
		translate: -50% 0;
		clip-path: polygon(50% 0, 0 100%, 100% 100%);
	}

	.tooltip-bubble[data-arrow][data-resolved-side="left"]::after {
		left: 100%;
		top: var(--tooltip-arrow);
		width: 0.25rem;
		height: 0.5rem;
		translate: 0 -50%;
		clip-path: polygon(100% 50%, 0 0, 0 100%);
	}

	.tooltip-bubble[data-arrow][data-resolved-side="right"]::after {
		right: 100%;
		top: var(--tooltip-arrow);
		width: 0.25rem;
		height: 0.5rem;
		translate: 0 -50%;
		clip-path: polygon(0 50%, 100% 0, 100% 100%);
	}

	.tooltip-bubble {
		opacity: 0;
		transition:
			opacity 100ms ease-out,
			overlay 100ms allow-discrete,
			display 100ms allow-discrete;
	}

	.tooltip-bubble:popover-open {
		opacity: 1;
	}

	@starting-style {
		.tooltip-bubble:popover-open {
			opacity: 0;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.tooltip-bubble {
			transition: none;
		}
	}
</style>
