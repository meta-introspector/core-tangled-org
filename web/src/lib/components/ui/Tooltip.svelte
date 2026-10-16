<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import {
		popoverAnchorName,
		popoverOrigin,
		popoverSingleton,
		type PopoverOrigin
	} from "#lib/components/ui/popover.svelte.ts";

	export const tooltip = tv({
		slots: {
			wrapper: "inline-flex",
			// overflow-visible undoes the UA stylesheet's `overflow: auto` on [popover], which
			// would otherwise clip the arrow off at the bubble's padding box
			bubble: "tooltip-bubble fixed inset-auto z-50 m-none h-fit w-max max-w-64 popover-transition overflow-visible rounded-sm bg-background-emphasis px-xs pt-1.5 pb-2xs typography-paragraph-small text-foreground-inverted shadow-regular"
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

	// hovering a second trigger while one tooltip is up should swap them, not stack them.
	// `popover="hint"` would do this natively but is not widely supported yet, so keep a
	// module-level singleton the way Dropdown keeps its groups.
	const tooltipSingleton = popoverSingleton();

	const SKIP_DELAY = 300;
	let lastHiddenAt = 0;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import { onMount } from "svelte";
	import { popoverExit } from "#lib/popoverExit.ts";

	interface Props {
		content: string | Snippet;
		side?: TooltipVariants["side"];
		/** ms to wait before opening on hover. Keyboard focus always opens immediately. */
		delay?: number;
		/** Skip the tooltip entirely — handy when the label is only useful in some states. */
		disabled?: boolean;
		/** Two-way: set it to drive the tooltip yourself, e.g. a transient "Copied!". */
		open?: boolean;
		arrow?: boolean;
		id?: string;
		class?: string;
		bubbleClass?: string;
		origin?: PopoverOrigin;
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
		origin,
		children
	}: Props = $props();

	const classes = $derived(tooltip({ side }));
	const fallbackId = $props.id();
	const bubbleId = $derived(id ?? fallbackId);
	// anchor-name has to be a custom ident and unique per instance, so it cannot live in the
	// stylesheet — derive it from the same id the bubble is labelled with
	const anchorName = $derived(popoverAnchorName("tooltip", bubbleId));

	let wrapperEl = $state<HTMLElement>();
	let bubbleEl = $state<HTMLElement>();
	let timer: ReturnType<typeof setTimeout> | undefined;

	// The arrow cannot be driven off `side`: position-try flips the bubble to the opposite
	// edge without touching any attribute, so a preference of "top" can render below the
	// trigger and the arrow would point away from it. Both the edge the bubble actually
	// landed on and the arrow's offset along that edge are therefore measured from geometry.
	// undefined until the first measurement, so `side` stays the honest answer until then
	let measuredSide = $state<TooltipVariants["side"] | undefined>();
	const resolvedSide = $derived(measuredSide ?? side);
	let arrowOffset = $state(0);

	const ARROW_INSET = 8;

	const measureArrow = () => {
		if (!arrow || !bubbleEl || !wrapperEl) return;
		const box = bubbleEl.getBoundingClientRect();
		const trigger = wrapperEl.getBoundingClientRect();
		if (box.width === 0) return;
		const style = getComputedStyle(bubbleEl);
		const width = Number.parseFloat(style.width);
		const height = Number.parseFloat(style.height);
		const [originX, originY] = style.transformOrigin.split(" ").map(Number.parseFloat);
		const left = box.left - originX * (1 - box.width / width);
		const top = box.top - originY * (1 - box.height / height);
		const bubble = { left, top, width, height };

		const vertical = side === "top" || side === "bottom";
		measuredSide = vertical
			? bubble.top >= trigger.bottom - 1
				? "bottom"
				: "top"
			: bubble.left >= trigger.right - 1
				? "right"
				: "left";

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
		tooltipSingleton.claim(hide);
		bubbleEl?.showPopover();
	};

	const hide = () => {
		cancel();
		tooltipSingleton.release(hide);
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
		// touch has no hover: the tap would open the tooltip and swallow the visual feedback
		// of whatever was actually tapped
		if (event.pointerType === "touch") return;
		scheduleShow();
	};

	const onFocusIn = () => {
		// no delay on focus: aria-describedby only resolves while the bubble is rendered, so
		// it has to be up by the time a keyboard user lands on the trigger
		if (!disabled) show();
	};

	const onToggle = (event: Event) => {
		const { newState } = event as ToggleEvent;
		open = newState === "open";
		if (!open) lastHiddenAt = Date.now();
	};

	$effect(() => {
		if (!bubbleEl) return;
		if (open) bubbleEl.showPopover();
		else bubbleEl.hidePopover();
	});

	$effect(() => {
		if (disabled) hide();
	});

	$effect(() => {
		if (!open) return;
		measureArrow();

		const onKeydown = (event: KeyboardEvent) => {
			if (event.key === "Escape") hide();
		};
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

		wrapper.addEventListener("pointerenter", onPointerEnter);
		wrapper.addEventListener("pointerleave", hide);
		wrapper.addEventListener("focusin", onFocusIn);
		wrapper.addEventListener("focusout", hide);
		wrapper.addEventListener("click", hide);

		// point aria-describedby at whatever interactive element is inside rather than at the
		// wrapper span, which AT ignores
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
			tooltipSingleton.release(hide);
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
	{@attach popoverExit()}
	{@attach popoverOrigin(
		() => wrapperEl,
		() => origin
	)}
>
	{#if typeof content === "string"}
		{content}
	{:else}
		{@render content()}
	{/if}
</div>

<style>
	/* anchor positioning went Baseline in early 2026; without it the popover falls back to
	   the UA's centred position, same trade-off Dropdown already takes */
	@supports (position-area: bottom) and (position-try: flip-block) {
		.tooltip-bubble {
			position: absolute;
			/* the gap between trigger and bubble — margin, because position-area owns inset */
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

	/* the arrow exactly fills the 0.25rem gap, so its tip meets the trigger's edge. */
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
</style>
