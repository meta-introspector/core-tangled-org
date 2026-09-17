<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import {
		popoverAnchorName,
		popoverOrigin,
		popoverSingleton,
		type PopoverOrigin
	} from "$lib/components/ui/popover.svelte";

	export const hovercard = tv({
		slots: {
			// the wrapper is the anchor: inline-flex so it hugs the trigger and the card
			// lines up with it rather than with a full-width box
			wrapper: "inline-flex",
			// overflow-visible so the card's own content (e.g. a nested popover) isn't clipped
			// pointer-events-auto because the card is a child of whatever the trigger sits in,
			// and a card the pointer falls through closes the moment it is reached for
			card: "hovercard-card pointer-events-auto fixed inset-auto z-50 m-0 h-fit popover-transition overflow-visible rounded-sm border border-border-default bg-background-default text-foreground-default shadow-regular"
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
			side: "bottom"
		}
	});

	export type HovercardVariants = VariantProps<typeof hovercard>;

	// hovering a second trigger should swap cards, not stack them. native popover="hint"
	// would do this for us but isn't widely supported yet, so keep a module-level
	// singleton the way Tooltip and Dropdown do.
	const cardSingleton = popoverSingleton();
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import { onMount } from "svelte";
	import { popoverExit } from "$lib/popoverExit";

	interface Props {
		// the trigger — an avatar, a name, anything
		children: Snippet;
		// the card body, rendered inside the popover
		content: Snippet;
		// ms to wait on hover before opening
		openDelay?: number;
		// ms to wait before closing, bridging the gap so the pointer can reach the card
		closeDelay?: number;
		// skip the card entirely — handy where a hovercard would only be noise
		disabled?: boolean;
		// which edge of the trigger the card hangs off
		side?: HovercardVariants["side"];
		// wrapper (anchor) class
		class?: string;
		// extends the card's own classes, e.g. width and padding
		cardClass?: string;
		// fired when the card opens; a good place to lazily load its content
		onOpen?: () => void;
		origin?: PopoverOrigin;
	}

	let {
		children,
		content,
		openDelay = 500,
		closeDelay = 150,
		disabled = false,
		side = "bottom",
		class: className,
		cardClass,
		onOpen,
		origin
	}: Props = $props();

	const classes = $derived(hovercard({ side }));

	let wrapperEl = $state<HTMLElement>();
	let cardEl = $state<HTMLElement>();

	const uid = $props.id();
	const cardId = `hovercard-${uid}`;
	// anchor-name must be a unique custom ident per instance, so derive it from the id
	const anchorName = popoverAnchorName("hovercard", uid);

	let openTimer: ReturnType<typeof setTimeout> | undefined;
	let closeTimer: ReturnType<typeof setTimeout> | undefined;
	let open = $state(false);

	const clearTimers = () => {
		clearTimeout(openTimer);
		clearTimeout(closeTimer);
		openTimer = closeTimer = undefined;
	};

	const show = () => {
		clearTimers();
		cardSingleton.claim(hide);
		// showPopover throws if already open, which the hover bridge can retrigger
		if (cardEl && !cardEl.matches(":popover-open")) cardEl.showPopover();
	};

	const hide = () => {
		clearTimers();
		if (!cardEl?.matches(":popover-open")) return;
		// keep the card up while a nested popover (e.g. a modal launched from it) is open,
		// otherwise clicking into it from the card would dismiss the card out from under it
		if (cardEl.querySelector(":popover-open")) return;
		cardSingleton.release(hide);
		cardEl.hidePopover();
	};

	const scheduleShow = (event: PointerEvent) => {
		// touch has no hover; a tap would open the card and swallow the tap's own action
		if (disabled || event.pointerType === "touch") return;
		clearTimeout(closeTimer);
		openTimer = setTimeout(show, openDelay);
	};

	const scheduleHide = () => {
		clearTimeout(openTimer);
		closeTimer = setTimeout(hide, closeDelay);
	};

	const keepOpen = () => clearTimeout(closeTimer);

	const onToggle = (event: Event) => {
		const isOpen = (event as ToggleEvent).newState === "open";
		open = isOpen;
		if (isOpen) onOpen?.();
		else cardSingleton.release(hide);
	};

	onMount(() => {
		const wrapper = wrapperEl;
		const cardNode = cardEl;
		if (!wrapper) return;

		// handlers live here rather than in the markup: a span carrying pointer handlers
		// has no honest ARIA role for the a11y lint, and pointerenter/leave fire on the
		// wrapper's own boundary, which encloses whatever trigger the caller passed
		wrapper.addEventListener("pointerenter", scheduleShow);
		wrapper.addEventListener("pointerleave", scheduleHide);
		cardNode?.addEventListener("pointerenter", keepOpen);
		cardNode?.addEventListener("pointerleave", scheduleHide);

		return () => {
			wrapper.removeEventListener("pointerenter", scheduleShow);
			wrapper.removeEventListener("pointerleave", scheduleHide);
			cardNode?.removeEventListener("pointerenter", keepOpen);
			cardNode?.removeEventListener("pointerleave", scheduleHide);
			clearTimers();
			cardSingleton.release(hide);
		};
	});

	$effect(() => {
		if (disabled) hide();
	});

	$effect(() => {
		if (!open) return;
		const onKeydown = (event: KeyboardEvent) => {
			if (event.key === "Escape") hide();
		};
		document.addEventListener("keydown", onKeydown);
		return () => document.removeEventListener("keydown", onKeydown);
	});
</script>

<span
	bind:this={wrapperEl}
	class={classes.wrapper({ class: className })}
	style="anchor-name: {anchorName}"
>
	{@render children()}
</span>

{#if !disabled}
	<div
		bind:this={cardEl}
		id={cardId}
		popover="manual"
		data-side={side}
		style="position-anchor: {anchorName}"
		class={classes.card({ class: cardClass })}
		ontoggle={onToggle}
		{@attach popoverExit()}
		{@attach popoverOrigin(
			() => wrapperEl,
			() => origin
		)}
	>
		{@render content()}
	</div>
{/if}

<style>
	/* anchor positioning went Baseline in early 2026; without it the card falls back to
	   the UA's centred position, the same trade-off Tooltip and Dropdown take. above and
	   below the trigger the card aligns on its left edge; beside it, it centres. */
	@supports (position-area: bottom) and (position-try: flip-block) {
		.hovercard-card {
			position: absolute;
			position-try: flip-block, flip-inline;
		}

		.hovercard-card[data-side="bottom"] {
			margin-block: 0.375rem;
			position-area: block-end span-inline-end;
		}

		.hovercard-card[data-side="top"] {
			margin-block: 0.375rem;
			position-area: block-start span-inline-end;
		}

		.hovercard-card[data-side="left"] {
			margin-inline: 0.375rem;
			position-area: inline-start;
		}

		.hovercard-card[data-side="right"] {
			margin-inline: 0.375rem;
			position-area: inline-end;
		}
	}
</style>
