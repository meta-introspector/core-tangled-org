<script lang="ts">
	import type { Snippet } from "svelte";
	import getCaretCoordinates from "textarea-caret";

	const VIEWPORT_INSET = 8;
	const PANEL_GAP = 6;

	interface Props {
		textarea?: HTMLTextAreaElement;
		disabled?: boolean;
		children: Snippet;
	}

	let { textarea, disabled = false, children }: Props = $props();

	let panelEl = $state<HTMLElement>();
	let position = $state({ left: 0, top: 0 });
	let pressing = false;
	let touch = false;
	let dismissed = "";
	let frame = 0;

	const hide = () => {
		if (panelEl?.matches(":popover-open")) panelEl.hidePopover();
	};

	const place = (el: HTMLTextAreaElement, panel: HTMLElement): boolean => {
		const rect = el.getBoundingClientRect();
		const start = getCaretCoordinates(el, el.selectionStart);
		const end = getCaretCoordinates(el, el.selectionEnd);
		const startTop = rect.top + start.top - el.scrollTop;
		const endBottom = rect.top + end.top - el.scrollTop + end.height;
		if (endBottom < rect.top || startTop > rect.bottom) return false;
		const anchor =
			start.top === end.top ? (start.left + end.left) / 2 : Math.min(start.left, end.left);
		const viewport = document.documentElement;
		const { offsetWidth: width, offsetHeight: height } = panel;
		const left = Math.max(
			VIEWPORT_INSET,
			Math.min(
				rect.left + anchor - el.scrollLeft - width / 2,
				viewport.clientWidth - width - VIEWPORT_INSET
			)
		);
		const above = Math.max(startTop, rect.top) - PANEL_GAP - height;
		const top = above >= VIEWPORT_INSET ? above : Math.min(endBottom, rect.bottom) + PANEL_GAP;
		position = { left, top };
		panel.dataset.popoverOrigin = above >= VIEWPORT_INSET ? "bottom-center" : "top-center";
		return true;
	};

	const update = () => {
		const el = textarea;
		const panel = panelEl;
		if (!el || !panel) return;
		const { selectionStart: start, selectionEnd: end } = el;
		const range = `${start}:${end}`;
		if (range !== dismissed) dismissed = "";
		const focused = document.activeElement === el || panel.contains(document.activeElement);
		if (
			disabled ||
			pressing ||
			touch ||
			!focused ||
			dismissed ||
			el.value.slice(start, end).trim() === ""
		)
			return hide();
		if (!panel.matches(":popover-open")) panel.showPopover();
		if (!place(el, panel)) hide();
	};

	const schedule = () => {
		cancelAnimationFrame(frame);
		frame = requestAnimationFrame(update);
	};

	export const dismiss = (): boolean => {
		if (!textarea || !panelEl?.matches(":popover-open")) return false;
		dismissed = `${textarea.selectionStart}:${textarea.selectionEnd}`;
		hide();
		return true;
	};

	$effect(() => {
		const el = textarea;
		if (!el) return;
		const press = (event: PointerEvent) => {
			pressing = true;
			touch = event.pointerType === "touch";
			hide();
		};
		const release = () => {
			if (!pressing) return;
			pressing = false;
			schedule();
		};
		const typed = () => {
			touch = false;
			schedule();
		};
		const reposition = () => {
			if (panelEl?.matches(":popover-open")) schedule();
		};
		el.addEventListener("pointerdown", press);
		el.addEventListener("keyup", typed);
		el.addEventListener("select", schedule);
		el.addEventListener("selectionchange", schedule);
		el.addEventListener("input", schedule);
		el.addEventListener("blur", schedule);
		window.addEventListener("pointerup", release);
		window.addEventListener("pointercancel", release);
		window.addEventListener("scroll", reposition, true);
		window.addEventListener("resize", reposition);
		return () => {
			cancelAnimationFrame(frame);
			el.removeEventListener("pointerdown", press);
			el.removeEventListener("keyup", typed);
			el.removeEventListener("select", schedule);
			el.removeEventListener("selectionchange", schedule);
			el.removeEventListener("input", schedule);
			el.removeEventListener("blur", schedule);
			window.removeEventListener("pointerup", release);
			window.removeEventListener("pointercancel", release);
			window.removeEventListener("scroll", reposition, true);
			window.removeEventListener("resize", reposition);
		};
	});

	$effect(() => {
		if (disabled) hide();
	});

	const handleKeydown = (event: KeyboardEvent) => {
		if (event.key !== "Escape") return;
		event.preventDefault();
		event.stopPropagation();
		dismiss();
		textarea?.focus();
	};
</script>

<div
	bind:this={panelEl}
	popover="manual"
	role="toolbar"
	aria-label="Formatting"
	tabindex={-1}
	style:left="{position.left}px"
	style:top="{position.top}px"
	class="fixed inset-auto z-50 m-none hidden h-fit w-max popover-transition items-center gap-3xs overflow-visible rounded-md bg-background-default p-2xs text-foreground-default shadow-regular edge-ring open:flex dark:shadow-none"
	onpointerdown={(event) => event.preventDefault()}
	onfocusout={schedule}
	onkeydown={handleKeydown}
>
	{@render children()}
</div>
