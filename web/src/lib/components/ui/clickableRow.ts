import type { Attachment } from "svelte/attachments";
import { on } from "svelte/events";
import { tv } from "tailwind-variants";

// the look of a row or card whose title is a RowLink: pointer, hover, and a focus ring
// while the title link (or a rowAction row's button) has keyboard focus
export const clickableRow = tv({
	base: [
		"cursor-pointer",
		"has-[[data-row-link]:focus-visible]:outline-2 has-[[data-row-link]:focus-visible]:-outline-offset-2 has-[[data-row-link]:focus-visible]:outline-border-focus",
		"has-[[data-row-action]:focus-visible]:outline-2 has-[[data-row-action]:focus-visible]:-outline-offset-2 has-[[data-row-action]:focus-visible]:outline-border-focus"
	],
	variants: {
		hover: {
			subtle: "transition-colors duration-150 ease-out-strong hover:bg-background-subtle motion-reduce:transition-none",
			none: ""
		}
	},
	defaultVariants: { hover: "subtle" }
});

// a popover (a hovercard, a menu) renders inside the row but isn't part of it
const CONTROLS =
	"a, button, input, select, textarea, label, summary, [role=button], [role=menuitem], [role=checkbox], [contenteditable], [popover]";

// whether a click is on the row itself: not already handled, not inside a nested row,
// and not on another control
const hitsRow = (row: HTMLElement, event: MouseEvent) => {
	if (event.defaultPrevented) return false;
	const target = event.target as Element;
	if (target.closest("[data-clickable-row]") !== row) return false;
	const control = target.closest(CONTROLS);
	return !(control && row.contains(control));
};

// whether the row holds a text selection, which the click that just ended it made
const selectsText = (row: HTMLElement) => {
	const selection = getSelection();
	return Boolean(
		selection &&
		selection.toString() !== "" &&
		(row.contains(selection.anchorNode) || row.contains(selection.focusNode))
	);
};

const activates = (row: HTMLElement, event: MouseEvent) => hitsRow(row, event) && !selectsText(row);

// a click anywhere on the row follows its title link, so the title stays the one real
// link (copy link, focus, screen readers) and every other word stays selectable. the
// click is left alone when it ends a text selection, lands on another control, or is
// not a primary click; cmd/ctrl-click and middle-click open the title in a new tab
export const rowLink: Attachment<HTMLElement> = (row) => {
	row.dataset.clickableRow = "";

	const passes = (event: MouseEvent) =>
		activates(row, event) ? row.querySelector<HTMLAnchorElement>("a[data-row-link]") : null;

	const openInNewTab = (link: HTMLAnchorElement) => window.open(link.href, "_blank", "noopener");

	const offClick = on(row, "click", (event) => {
		if (event.button !== 0) return;
		const link = passes(event);
		if (!link) return;
		if (event.metaKey || event.ctrlKey) openInNewTab(link);
		else link.click();
	});
	const offAux = on(row, "auxclick", (event) => {
		if (event.button !== 1) return;
		const link = passes(event);
		if (link) openInNewTab(link);
	});
	// a middle press would start autoscroll on some platforms instead
	const offDown = on(row, "mousedown", (event) => {
		if (event.button === 1 && passes(event)) event.preventDefault();
	});

	return () => {
		offClick();
		offAux();
		offDown();
		delete row.dataset.clickableRow;
	};
};

// a row whose activation acts on the page instead of navigating, like picking a commit:
// a primary click anywhere on the row calls onActivate under the same rules as rowLink,
// so its text stays selectable and its other controls keep their own click. keyboard
// users need a real button inside the row doing the same thing; give it data-row-action
// so the row draws the focus ring for it
export const rowAction =
	(onActivate: (event: MouseEvent) => void): Attachment<HTMLElement> =>
	(row) => {
		row.dataset.clickableRow = "";

		const offClick = on(row, "click", (event) => {
			if (event.button === 0 && activates(row, event)) onActivate(event);
		});
		// shift-click extends a range here, so it mustn't extend a text selection instead
		const offDown = on(row, "mousedown", (event) => {
			if (event.button !== 0 || !event.shiftKey || !hitsRow(row, event)) return;
			event.preventDefault();
			if (selectsText(row)) getSelection()?.removeAllRanges();
		});

		return () => {
			offClick();
			offDown();
			delete row.dataset.clickableRow;
		};
	};
