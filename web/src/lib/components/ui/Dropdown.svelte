<script module lang="ts">
	import type { Snippet } from "svelte";
	import { SvelteMap, SvelteSet } from "svelte/reactivity";
	import { tv, type VariantProps } from "tailwind-variants";
	import type { ButtonVariants } from "$lib/components/ui/Button.svelte";
	import type { PopoverOrigin } from "$lib/components/ui/popover.svelte";

	export const dropdown = tv({
		slots: {
			root: "relative inline-flex",
			plainTrigger:
				"min-h-0 gap-2xs border-0 bg-transparent p-none text-inherit hover:bg-transparent aria-expanded:bg-transparent",
			menu: "dropdown-menu fixed inset-auto z-50 m-none h-fit max-h-[calc(100dvh-1rem)] w-56 max-w-[calc(100vw-1rem)] popover-transition touch-pan-y overflow-auto overscroll-contain rounded-md border-0 bg-background-default p-1 text-foreground-default shadow-lg ring ring-alpha-dark-10 [-webkit-overflow-scrolling:touch] [&>hr]:-mx-1 [&>hr]:my-1 [&>hr]:w-auto"
		},
		variants: {
			align: {
				left: {},
				right: {}
			}
		},
		defaultVariants: {
			align: "left"
		}
	});

	export type DropdownVariants = VariantProps<typeof dropdown>;

	export interface DropdownProps {
		id?: string;
		group?: string;
		variant?: "plain" | "button";
		buttonVariant?: ButtonVariants["variant"];
		size?: ButtonVariants["size"];
		insetShadow?: ButtonVariants["insetShadow"];
		square?: boolean;
		align?: DropdownVariants["align"];
		label?: string;
		disabled?: boolean;
		menuClass?: string;
		triggerClass?: string;
		matchTriggerWidth?: boolean;
		class?: string;
		trigger: Snippet;
		children: Snippet;
		xOffset?: number;
		title?: string;
		origin?: PopoverOrigin;
		onOpenChange?: (open: boolean) => void;
	}

	// opening one dropdown in a group closes its siblings.
	const groups = new SvelteMap<string, SvelteSet<() => void>>();

	function registerDropdown(group: string | undefined, close: () => void) {
		if (!group) return () => {};
		let set = groups.get(group);
		if (!set) {
			set = new SvelteSet();
			groups.set(group, set);
		}
		set.add(close);
		return () => {
			set.delete(close);
			if (set.size === 0) groups.delete(group);
		};
	}

	function closeGroupExcept(group: string | undefined, keep: () => void) {
		if (!group) return;
		groups.get(group)?.forEach((close) => {
			if (close !== keep) close();
		});
	}
</script>

<script lang="ts">
	import { onMount, setContext, tick } from "svelte";
	import { popoverExit } from "$lib/popoverExit";
	import { popoverOrigin } from "$lib/components/ui/popover.svelte";
	import Button from "$lib/components/ui/Button.svelte";

	let {
		id,
		group,
		variant = "plain",
		buttonVariant = "default",
		insetShadow = false,
		square,
		size,
		align = "left",
		label,
		disabled = false,
		menuClass,
		triggerClass,
		matchTriggerWidth = false,
		class: className,
		trigger,
		children,
		xOffset,
		title,
		origin,
		onOpenChange
	}: DropdownProps = $props();

	let open = $state(false);
	let fixedTrigger = $state(false);
	const classes = $derived(dropdown({ align }));
	let triggerElement = $state<HTMLAnchorElement | HTMLButtonElement>();
	let menuElement = $state<HTMLElement>();
	const fallbackId = $props.id();
	const menuId = $derived(id ?? fallbackId);
	const anchorName = $derived(`--dropdown-${menuId.replace(/[^a-zA-Z0-9_-]/g, "-")}`);

	const focusTrigger = () => {
		triggerElement?.focus();
	};
	let items: HTMLElement[] = [];

	const close = () => {
		if (open) menuElement?.hidePopover();
	};

	const onToggle = (event: Event) => {
		const { newState } = event as ToggleEvent;
		open = newState === "open";
		onOpenChange?.(open);
		if (!open) return;

		closeGroupExcept(group, close);
	};

	const inFixedAncestor = (el: Element | undefined) => {
		for (let node = el?.parentElement; node; node = node.parentElement) {
			if (getComputedStyle(node).position === "fixed") return true;
		}
		return false;
	};

	const focusItem = (index: number) => {
		if (items.length === 0) return;
		const wrapped = ((index % items.length) + items.length) % items.length;
		items[wrapped]?.focus({ preventScroll: true });
	};

	const onTriggerKeydown = (event: KeyboardEvent) => {
		if (!open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
			event.preventDefault();
			triggerElement?.click();
		}
	};

	const onMenuKeydown = (event: KeyboardEvent) => {
		const currentIndex = items.indexOf(event.target as HTMLElement);
		switch (event.key) {
			case "ArrowDown":
				event.preventDefault();
				focusItem(currentIndex + 1);
				break;
			case "ArrowUp":
				event.preventDefault();
				focusItem(currentIndex - 1);
				break;
			case "Home":
				event.preventDefault();
				focusItem(0);
				break;
			case "End":
				event.preventDefault();
				focusItem(items.length - 1);
				break;
			case "Escape":
				event.preventDefault();
				menuElement?.hidePopover();
				focusTrigger();
				break;
			case "Tab":
				menuElement?.hidePopover();
				break;
		}
	};

	$effect(() => {
		if (open) {
			tick().then(() => items[0]?.focus({ preventScroll: true }));
		}
	});

	setContext("dropdown-close", close);
	setContext("dropdown-register", (el: HTMLElement) => {
		const index = items.findIndex(
			(item) => item.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING
		);
		if (index === -1) {
			items.push(el);
		} else {
			items.splice(index, 0, el);
		}
		return () => {
			items = items.filter((item) => item !== el);
		};
	});

	onMount(() => {
		return registerDropdown(group, close);
	});
</script>

<div class={classes.root({ class: className })} {title}>
	<Button
		bind:ref={triggerElement}
		variant={variant === "button" ? buttonVariant : "ghost"}
		{size}
		class={variant === "button" ? triggerClass : classes.plainTrigger({ class: triggerClass })}
		popovertarget={menuId}
		popovertargetaction="toggle"
		style="anchor-name: {anchorName}"
		onkeydown={onTriggerKeydown}
		aria-haspopup="menu"
		aria-expanded={open}
		aria-controls={menuId}
		aria-label={label}
		{insetShadow}
		{square}
		{disabled}
	>
		{@render trigger()}
	</Button>

	<div
		bind:this={menuElement}
		id={menuId}
		data-align={align}
		data-match-trigger={matchTriggerWidth ? "" : undefined}
		data-fixed={fixedTrigger ? "" : undefined}
		popover="auto"
		onbeforetoggle={(event) => {
			if (event.newState === "open") fixedTrigger = inFixedAncestor(triggerElement);
		}}
		ontoggle={onToggle}
		class={classes.menu({ class: menuClass })}
		role="menu"
		tabindex={-1}
		onkeydown={onMenuKeydown}
		style="position-anchor: {anchorName}; transform: translateX({xOffset}px)"
		{@attach popoverExit()}
		{@attach popoverOrigin(
			() => triggerElement,
			() => origin
		)}
	>
		{@render children()}
	</div>
</div>

<style>
	@supports (position-area: bottom) and (position-try: flip-block) {
		.dropdown-menu {
			position: absolute;
			margin-top: 0.5rem;
			position-try: flip-block;
		}

		.dropdown-menu[data-fixed] {
			position: fixed;
		}

		.dropdown-menu[data-align="left"] {
			position-area: block-end span-inline-end;
		}

		.dropdown-menu[data-align="right"] {
			position-area: block-end span-inline-start;
		}

		.dropdown-menu[data-match-trigger] {
			width: anchor-size(width);
		}
	}
</style>
