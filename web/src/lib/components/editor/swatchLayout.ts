import type { Editor } from "@pierre/diffs/edit";
import type { ColorToken } from "#lib/components/editor/cssSwatches.ts";

type Row = { line: number; center: number; tokens: ColorToken[] };
type Inline = { line: number; center: number; right: number; token: ColorToken };
export type SwatchLayout = { rows: Row[]; inline: Inline[]; columns: number; gutter: number };

export function watchSwatches(
	host: HTMLElement,
	editor: Editor<"file", undefined, undefined>,
	update: (layout: SwatchLayout) => void
) {
	const root = host.shadowRoot!;
	const scroll = host.parentElement!;
	const sheet = new CSSStyleSheet();
	// pierre can anchor the caret before # to the end of the previous token
	sheet.replaceSync(`
		[data-swatch-space] { letter-spacing: 1.375rem; }
		[data-swatch-space="blank"] { letter-spacing: calc(1.375rem - 1ch); }
	`);
	root.adoptedStyleSheets.push(sheet);
	let colors: ColorToken[] = [];
	let byLine: Map<number, { token: ColorToken; character: number }[]> | undefined;
	let marked = new Set<Element>();
	let frame = 0;
	let measured: SwatchLayout = { rows: [], inline: [], columns: 0, gutter: 0 };
	const windowed = () => colors.length > 128;
	function showWindow() {
		const left = root.querySelector("[data-code]")?.scrollLeft ?? 0;
		const { scrollTop, clientHeight } = scroll;
		const visible = ({ center }: { center: number }) =>
			!windowed() || (center >= scrollTop - 100 && center <= scrollTop + clientHeight + 100);
		update({
			...measured,
			rows: measured.rows.filter(visible),
			inline: measured.inline
				.filter(visible)
				.map((mark) => ({ ...mark, right: mark.right - left }))
		});
	}
	function measure() {
		frame = 0;
		const lines = root.querySelector("[data-content]")?.children;
		const doc = editor.getEditState()?.document;
		if (!lines || !doc) return;
		if (!byLine) {
			byLine = new Map();
			for (const token of colors) {
				const { line, character } = doc.positionAt(token.offset);
				const group = byLine.get(line);
				if (group) group.push({ token, character });
				else byLine.set(line, [{ token, character }]);
			}
		}
		const next = new Set<Element>();
		const targets = new Map<ColorToken, Element>();
		for (const [line, group] of byLine) {
			const el = lines[line];
			if (!el || group.length > 32) continue;
			for (const { token, character } of group) {
				const span = el.querySelector(`:scope > [data-char="${character}"]`);
				const before = span?.previousElementSibling;
				if (
					!span?.textContent ||
					!(
						span.textContent.startsWith(token.source) ||
						token.source.startsWith(span.textContent)
					) ||
					!before ||
					!/^[ :,(/]$/.test(before.textContent)
				)
					continue;
				next.add(before);
				targets.set(token, span);
			}
		}
		let changed = false;
		for (const el of marked)
			if (!next.has(el)) {
				el.removeAttribute("data-swatch-space");
				changed = true;
			}
		for (const el of next)
			if (!marked.has(el)) {
				el.setAttribute("data-swatch-space", el.textContent === " " ? "blank" : "");
				changed = true;
			}
		marked = next;
		if (changed) {
			// pierre doesn’t remeasure the caret when letter spacing changes
			const view = editor.getViewState();
			if (view.selections?.length) editor.setViewState(view);
		}
		const box = host.getBoundingClientRect();
		const zoom = host.currentCSSZoom || 1;
		const left = root.querySelector("[data-code]")?.scrollLeft ?? 0;
		const rows: Row[] = [],
			inline: Inline[] = [];
		let columns = 0;
		for (const [line, group] of byLine) {
			const el = lines[line];
			if (!el) continue;
			const rect = el.getBoundingClientRect();
			const center = (rect.top + rect.height / 2 - box.top) / zoom;
			const fallback: ColorToken[] = [];
			for (const { token } of group) {
				const span = targets.get(token);
				if (!span) fallback.push(token);
				else {
					const r = span.getBoundingClientRect();
					inline.push({
						token,
						line,
						center: (r.top + r.height / 2 - box.top) / zoom,
						right: (r.left - box.left) / zoom + left
					});
				}
			}
			columns = Math.max(columns, fallback.length);
			if (fallback.length) rows.push({ line, center, tokens: fallback });
		}
		const gutter = root.querySelector("[data-gutter]")?.getBoundingClientRect().width ?? 0;
		measured = { rows, inline, columns: Math.min(4, columns), gutter: gutter / zoom };
		showWindow();
	}
	function schedule() {
		if (!frame) frame = requestAnimationFrame(measure);
	}
	const layout = new ResizeObserver(schedule);
	layout.observe(host);
	layout.observe(scroll);
	const render = new MutationObserver((records) => {
		if (
			records.some(
				({ target }) =>
					!(target instanceof Element && target.closest("[data-editor-overlay]"))
			)
		)
			schedule();
	});
	render.observe(root, { childList: true, subtree: true, characterData: true });
	const listeners = new AbortController();
	root.addEventListener("scroll", showWindow, { capture: true, signal: listeners.signal });
	scroll.addEventListener("scroll", () => windowed() && showWindow(), {
		signal: listeners.signal
	});
	return {
		show(next: ColorToken[]) {
			colors = next;
			byLine = undefined;
			schedule();
		},
		stop() {
			root.adoptedStyleSheets = root.adoptedStyleSheets.filter((s) => s !== sheet);
			for (const el of marked) el.removeAttribute("data-swatch-space");
			cancelAnimationFrame(frame);
			layout.disconnect();
			render.disconnect();
			listeners.abort();
		}
	};
}
