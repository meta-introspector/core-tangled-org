<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import {
		popoverAnchorName,
		popoverOrigin,
		popoverResize,
		popoverSingleton,
		type PopoverOrigin
	} from "#lib/components/ui/popover.svelte.ts";

	export const hovercard = tv({
		slots: {
			// the wrapper is the anchor: inline-flex so it hugs the trigger and the card
			// lines up with it rather than with a full-width box
			wrapper: "inline-flex max-w-full min-w-0",
			// overflow-visible so the card's own content (e.g. a nested popover) isn't clipped
			// pointer-events-auto because the card is a child of whatever the trigger sits in,
			// and a card the pointer falls through closes the moment it is reached for
			card: "hovercard-card pointer-events-auto fixed inset-auto z-50 m-none h-fit popover-transition overflow-visible rounded-md bg-background-default text-foreground-default shadow-regular edge-ring"
		},
		variants: {
			align: {
				"top-left": {},
				"top-middle": {},
				"top-right": {},
				"bottom-left": {},
				"bottom-middle": {},
				"bottom-right": {},
				"left-top": {},
				"left-middle": {},
				"left-bottom": {},
				"right-top": {},
				"right-middle": {},
				"right-bottom": {}
			}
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
	import { flushSync, onMount } from "svelte";
	import { MediaQuery } from "svelte/reactivity";
	import { popoverExit } from "#lib/popoverExit.ts";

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
		// which corner or edge of the trigger the card hangs off
		align?: HovercardVariants["align"];
		// wrapper (anchor) class
		class?: string;
		// extends the card's own classes, e.g. width and padding
		cardClass?: string;
		// fired when the card opens; a good place to lazily load its content
		onOpen?: () => void;
		onIntent?: () => void;
		// checked at intent time, with the hover delay running while the check resolves
		canOpen?: () => Promise<boolean>;
		origin?: PopoverOrigin;
	}

	let {
		children,
		content,
		openDelay = 500,
		closeDelay = 150,
		disabled = false,
		align = "top-middle",
		class: className,
		cardClass,
		onOpen,
		onIntent,
		canOpen,
		origin
	}: Props = $props();

	const classes = $derived(hovercard({ align }));

	const noHover = new MediaQuery("(hover: none)");
	const inactive = $derived(disabled || noHover.current);

	let wrapperEl = $state<HTMLElement>();
	let cardEl = $state<HTMLElement>();

	const uid = $props.id();
	const cardId = `hovercard-${uid}`;
	// anchor-name must be a unique custom ident per instance, so derive it from the id
	const anchorName = popoverAnchorName("hovercard", uid);

	let openTimer: ReturnType<typeof setTimeout> | undefined;
	let closeTimer: ReturnType<typeof setTimeout> | undefined;
	let openRequest = 0;
	let open = $state(false);
	let mounted = $state(false);

	const cancelShow = () => {
		clearTimeout(openTimer);
		openTimer = undefined;
		openRequest++;
	};

	const clearTimers = () => {
		cancelShow();
		clearTimeout(closeTimer);
		closeTimer = undefined;
	};

	const show = () => {
		clearTimers();
		cardSingleton.claim(hide);
		flushSync(() => (mounted = true));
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

	const requestShow = (delay?: number) => {
		clearTimers();
		const request = openRequest;
		onIntent?.();
		const allowed = canOpen?.().catch(() => false);
		const showWhenReady = async () => {
			if (allowed && !(await allowed)) return;
			if (request === openRequest && !inactive) show();
		};

		if (delay === undefined) void showWhenReady();
		else openTimer = setTimeout(showWhenReady, delay);
	};

	export const toggle = () => {
		if (inactive) return false;
		if (cardEl?.matches(":popover-open")) {
			hide();
		} else {
			requestShow();
		}
		return true;
	};

	const scheduleShow = (event: PointerEvent) => {
		// touch has no hover; a tap would open the card and swallow the tap's own action
		if (inactive || event.pointerType === "touch") return;
		requestShow(openDelay);
	};

	const scheduleHide = () => {
		cancelShow();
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
		if (inactive) hide();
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

{#if !inactive}
	<div
		bind:this={cardEl}
		id={cardId}
		popover="manual"
		data-align={align}
		style="position-anchor: {anchorName}"
		class={classes.card({ class: cardClass })}
		ontoggle={onToggle}
		{@attach popoverExit((exiting) => {
			if (
				exiting ||
				cardEl?.matches(":popover-open") ||
				document.querySelector("dialog:modal")
			)
				return;
			mounted = false;
		})}
		{@attach popoverOrigin(
			() => wrapperEl,
			() => origin
		)}
	>
		{#if mounted}
			<div {@attach popoverResize}>
				<svelte:boundary>
					{@render content()}
					{#snippet failed()}
						<p class="typography-paragraph-small text-foreground-muted">
							Couldn't show this preview.
						</p>
					{/snippet}
				</svelte:boundary>
			</div>
		{/if}
	</div>
{/if}

<style>
	/* anchor positioning went Baseline in early 2026; without it the card falls back to
	   the UA's centred position, the same trade-off Tooltip and Dropdown take. above and
	   below the trigger the card aligns on its left edge; beside it, it centres. */
	@supports (top: anchor(bottom)) and (position-try: flip-block) {
		.hovercard-card {
			position-try:
				flip-block,
				flip-inline,
				flip-block flip-inline;
		}

		.hovercard-card[data-align="top-left"] {
			margin-block: 0.375rem;
			bottom: anchor(top);
			left: anchor(left);
		}

		.hovercard-card[data-align="top-middle"] {
			margin-block: 0.375rem;
			bottom: anchor(top);
			justify-self: anchor-center;
		}

		.hovercard-card[data-align="top-right"] {
			margin-block: 0.375rem;
			bottom: anchor(top);
			right: anchor(right);
		}

		.hovercard-card[data-align="bottom-left"] {
			margin-block: 0.375rem;
			top: anchor(bottom);
			left: anchor(left);
		}

		.hovercard-card[data-align="bottom-middle"] {
			margin-block: 0.375rem;
			top: anchor(bottom);
			justify-self: anchor-center;
		}

		.hovercard-card[data-align="bottom-right"] {
			margin-block: 0.375rem;
			top: anchor(bottom);
			right: anchor(right);
		}

		.hovercard-card[data-align="left-top"] {
			margin-inline: 0.375rem;
			right: anchor(left);
			top: anchor(top);
		}

		.hovercard-card[data-align="left-middle"] {
			margin-inline: 0.375rem;
			right: anchor(left);
			align-self: anchor-center;
		}

		.hovercard-card[data-align="left-bottom"] {
			margin-inline: 0.375rem;
			right: anchor(left);
			bottom: anchor(bottom);
		}

		.hovercard-card[data-align="right-top"] {
			margin-inline: 0.375rem;
			left: anchor(right);
			top: anchor(top);
		}

		.hovercard-card[data-align="right-middle"] {
			margin-inline: 0.375rem;
			left: anchor(right);
			align-self: anchor-center;
		}

		.hovercard-card[data-align="right-bottom"] {
			margin-inline: 0.375rem;
			left: anchor(right);
			bottom: anchor(bottom);
		}
	}
</style>
