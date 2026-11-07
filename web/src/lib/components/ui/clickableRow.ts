import type { Attachment } from "svelte/attachments";
import { on } from "svelte/events";
import { tv } from "tailwind-variants";

// the look of a row or card whose title is a RowLink: pointer, hover, and a focus ring
// while the title link has keyboard focus
export const clickableRow = tv({
	base: [
		"cursor-pointer",
		"has-[[data-row-link]:focus-visible]:outline-2 has-[[data-row-link]:focus-visible]:-outline-offset-2 has-[[data-row-link]:focus-visible]:outline-border-focus"
	],
	variants: {
		hover: {
			subtle: "hover:bg-background-subtle",
			none: ""
		}
	},
	defaultVariants: { hover: "subtle" }
});

const CONTROLS =
	"a, button, input, select, textarea, label, summary, [role=button], [role=menuitem], [role=checkbox], [contenteditable]";

// a click anywhere on the row follows its title link, so the title stays the one real
// link (copy link, focus, screen readers) and every other word stays selectable. the
// click is left alone when it ends a text selection, lands on another control, or is
// not a primary click; cmd/ctrl-click and middle-click open the title in a new tab
export const rowLink: Attachment<HTMLElement> = (row) => {
	row.dataset.clickableRow = "";

	const passes = (event: MouseEvent) => {
		if (event.defaultPrevented) return null;
		const target = event.target as Element;
		if (target.closest("[data-clickable-row]") !== row) return null;
		const control = target.closest(CONTROLS);
		if (control && row.contains(control)) return null;
		const selection = getSelection();
		if (
			selection &&
			selection.toString() !== "" &&
			(row.contains(selection.anchorNode) || row.contains(selection.focusNode))
		)
			return null;
		return row.querySelector<HTMLAnchorElement>("a[data-row-link]");
	};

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
