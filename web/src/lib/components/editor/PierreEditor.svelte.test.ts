import "tailwindcss/index.css";
import { createRawSnippet, mount, unmount } from "svelte";
import { expect, it, onTestFinished } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cssSwatches, type ColorToken } from "#lib/components/editor/cssSwatches.ts";
import PierreEditor from "#lib/components/editor/PierreEditor.svelte";

function textBoundary(token: HTMLElement, offset: number) {
	const range = document.createRange();
	range.setStart(token.firstChild!, offset);
	range.collapse(true);
	return range.getBoundingClientRect().left;
}

function center(node: Element) {
	const { top, height } = node.getBoundingClientRect();
	return top + height / 2;
}

function caretError(token: HTMLElement, offset: number) {
	const root = token.getRootNode() as ShadowRoot;
	const { left, width } = root.querySelector("[data-caret]")!.getBoundingClientRect();
	return Math.abs(left + width / 2 - textBoundary(token, offset));
}

function openEditor(
	css: string,
	oncaret?: (offset: number | undefined) => void,
	resolvedColors?: ColorToken[]
) {
	const target = document.body.appendChild(document.createElement("div"));
	let text = css;
	let preview: string | undefined;
	const component = mount(PierreEditor, {
		target,
		props: {
			name: "tangled-theme.css",
			contents: css,
			colorSwatches: resolvedColors ? () => resolvedColors : cssSwatches,
			oncaret,
			oncolorpreview: (value) => (preview = value),
			onchange: (value) => (text = value)
		}
	});
	onTestFinished(async () => {
		await unmount(component);
		target.remove();
	});
	return { component, target, text: () => text, preview: () => preview };
}

it("shows the skeleton until Pierre attaches with the supplied draft", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	const css = ":root { --ink: plum; }";
	const component = mount(PierreEditor, {
		target,
		props: {
			name: "tangled-theme.css",
			contents: css,
			skeleton: createRawSnippet(() => ({ render: () => "<div>placeholder</div>" }))
		}
	});
	onTestFinished(async () => {
		await unmount(component);
		target.remove();
	});
	expect(target.querySelector('[aria-busy="true"]')?.textContent).toContain("placeholder");
	await expect.poll(() => target.querySelector('[aria-busy="true"]')).toBeNull();
	expect(target.textContent).not.toContain("placeholder");
	expect(
		target
			.querySelector("diffs-container")
			?.shadowRoot?.querySelector('[contenteditable="true"]')?.textContent
	).toBe(css);
});

it("keeps the picker on its line and puts a color replacement on Pierre's undo stack", async () => {
	const css =
		"#abc {\n" + "/* line */\n".repeat(30) + "border: 1px solid #abc; color: #123456CC;\n}";
	const { component, target, text, preview } = openEditor(css);
	const picker = () =>
		target.querySelector<HTMLButtonElement>('[aria-label="Edit #123456CC on line 32"]');
	await expect.poll(picker).toBeTruthy();
	const host = target.querySelector("diffs-container")!;
	const scroll = host.parentElement!;
	scroll.style.height = "180px";
	scroll.scrollTop = scroll.scrollHeight;
	expect(scroll.scrollTop).toBeGreaterThan(0);
	const line = () => host.shadowRoot!.querySelector('[data-content] > [data-line="32"]')!;
	expect(Math.abs(center(line()) - center(picker()!))).toBeLessThan(1);
	await expect.poll(() => line().querySelector('span[style*="--diffs-token"]')).toBeTruthy();
	const dialog = page.getByRole("dialog", { name: "Edit color" });
	const field = dialog.getByRole("textbox", { name: "Hex color" });
	const edited = css.replace("#123456CC", "#334455CC");
	await userEvent.click(picker()!);
	await dialog.getByRole("slider", { name: "Saturation and brightness" }).click();
	await userEvent.keyboard("{ArrowRight}");
	expect(preview()).toMatch(/color: #[0-9a-f]{6}CC;/);
	await field.fill("#334455");
	expect(preview()).toBe(edited);
	expect(text()).toBe(css);
	await field.fill("zzzz");
	await expect.element(field).toHaveAttribute("aria-invalid", "true");
	const outside = target.appendChild(document.createElement("button"));
	outside.textContent = "Elsewhere";
	outside.style.cssText = "position: fixed; top: 0; right: 0";
	await userEvent.click(outside);
	await expect.poll(preview).toBeUndefined();
	expect(text()).toBe(edited);
	expect(document.activeElement).toBe(outside);
	component.jumpTo(0);
	const mod = navigator.platform.includes("Mac") ? "Meta" : "Control";
	await userEvent.keyboard(`{${mod}>}z{/${mod}}`);
	expect(text()).toBe(css);
	await userEvent.keyboard(`{${mod}>}{Shift>}z{/Shift}{/${mod}}`);
	expect(text()).toBe(edited);
});

it("keeps each swatch beside its hex and edits either side of the hash", async () => {
	const css = "a { color:#abc; background: #123456; }";
	let caret: number | undefined;
	const { target, text } = openEditor(css, (offset) => (caret = offset));
	const root = target.querySelector("diffs-container")!.shadowRoot!;
	const token = (hex: string) =>
		Array.from(root.querySelectorAll<HTMLElement>("[data-line] span")).find((span) =>
			span.textContent?.startsWith(hex)
		)!;
	for (const hex of ["#abc", "#123456"]) {
		const swatch = page.getByRole("button", { name: `Edit ${hex} on line 1` });
		await expect.element(swatch).toBeVisible();
		await expect.poll(() => token(hex)).toBeTruthy();
		const rightGap = () =>
			textBoundary(token(hex), 0) - swatch.element().getBoundingClientRect().right;
		await expect.poll(rightGap).toBeCloseTo(4, 0);
		const previous = token(hex).previousElementSibling as HTMLElement;
		const cellWidth = textBoundary(token(hex), 1) - textBoundary(token(hex), 0);
		const inkEnd = textBoundary(previous, 0) + (previous.textContent === " " ? 0 : cellWidth);
		const leftGap = swatch.element().getBoundingClientRect().left - inkEnd;
		expect(Math.abs(leftGap - rightGap())).toBeLessThan(1);
		expect(Math.abs(center(swatch.element()) - center(token(hex)))).toBeLessThan(3);
	}
	const hex = "#123456";
	const offset = css.indexOf(hex);
	for (const side of [1, 0]) {
		const span = token(hex);
		await userEvent.click(span, {
			position: {
				x: textBoundary(span, side) - span.getBoundingClientRect().left + (side ? -1 : 1),
				y: span.offsetHeight / 2
			}
		});
		await expect.poll(() => caret).toBe(offset + side);
		await expect.poll(() => caretError(token(hex), side)).toBeLessThan(1);
		await userEvent.keyboard(side ? "{ArrowLeft}" : "{ArrowRight}");
		await expect.poll(() => caretError(token(hex), 1 - side)).toBeLessThan(1);
	}
	await userEvent.keyboard("{Backspace}");
	expect(text()).toBe(css.replace(hex, hex.slice(1)));
	const picker = page.getByRole("button", { name: `Edit ${hex} on line 1` });
	await expect.element(picker).not.toBeInTheDocument();
	const mod = navigator.platform.includes("Mac") ? "Meta" : "Control";
	await userEvent.keyboard(`{${mod}>}z{/${mod}}`);
	expect(text()).toBe(css);
	await expect.element(picker).toBeVisible();
});

it("leaves history and the literal alone when the color hasn't changed", async () => {
	const css = "a { color:#abc; }";
	const { text } = openEditor(css);
	const before = localStorage.getItem("tangled.recentThemeColors");
	await page.getByRole("button", { name: "Edit #abc on line 1" }).click();
	const field = page.getByRole("textbox", { name: "Hex color" });
	await field.fill("#112233");
	await field.fill("#AABBCCFF");
	await userEvent.keyboard("{Enter}");
	expect(localStorage.getItem("tangled.recentThemeColors")).toBe(before);
	expect(text()).toBe(css);
});

it("keeps a CSS expression unless its color changes, then edits only that use", async () => {
	const source = "var(--ink, rgba(10, 20, 30, .5))";
	const css = `a { color: ${source}; }\nb { border-color: ${source}; }`;
	const { text, preview } = openEditor(css, undefined, [
		{ source, offset: css.lastIndexOf(source), hex: "#0a141e80" }
	]);
	const before = localStorage.getItem("tangled.recentThemeColors");
	const swatch = page.getByRole("button", { name: `Edit ${source} on line 2` });
	const field = page.getByRole("textbox", { name: "Hex color" });
	await swatch.click();
	expect((field.element() as HTMLInputElement).value).toBe("#0a141e80");
	await userEvent.keyboard("{Escape}");
	expect(text()).toBe(css);
	expect(localStorage.getItem("tangled.recentThemeColors")).toBe(before);
	await swatch.click();
	await field.fill("#abcdef");
	const edited = `a { color: ${source}; }\nb { border-color: #abcdef80; }`;
	expect(preview()).toBe(edited);
	await userEvent.keyboard("{Enter}");
	expect(text()).toBe(edited);
});

it("reuses a finished pick, including its alpha, from a different line", async () => {
	const css = "a { color:#010203; }\nb { color:#aabbcc; }";
	const { target, text, preview } = openEditor(css);
	const dialog = page.getByRole("dialog", { name: "Edit color" });
	await page.getByRole("button", { name: "Edit #010203 on line 1" }).click();
	await dialog.getByRole("textbox", { name: "Hex color" }).fill("#abc8ef88");
	await userEvent.keyboard("{Escape}");
	await page.getByRole("button", { name: "Edit #aabbcc on line 2" }).click();
	await dialog.getByRole("button", { name: "Use recent color #abc8ef88" }).click();
	const expected = css.replace("#010203", "#abc8ef88").replace("#aabbcc", "#abc8ef88");
	expect(preview()).toBe(expected);
	await dialog.getByRole("textbox", { name: "Hex color" }).click();
	await userEvent.keyboard("{Enter}");
	expect(text()).toBe(expected);
	expect(target.querySelector(":popover-open")).toBeNull();
});

it("reaches late colors in long and minified sheets without mounting every picker", async () => {
	const css =
		":root {\n" +
		"color: #abc;\n".repeat(512) +
		"--ramp: " +
		"#def ".repeat(512) +
		"#123456;\n}";
	const { target, text } = openEditor(css);
	const picker = (hex: string) =>
		target.querySelector<HTMLButtonElement>(`[aria-label^="Edit ${hex} "]`);
	await expect.poll(() => picker("#abc")).toBeTruthy();
	expect(target.querySelectorAll("button[aria-haspopup=dialog]").length).toBeLessThan(128);
	const scroll = target.querySelector("diffs-container")!.parentElement!;
	scroll.scrollTop = scroll.scrollHeight;
	await expect.poll(() => picker("#def")).toBeTruthy();
	expect(picker("#123456")).toBeNull();
	const row = picker("#def")!.closest<HTMLElement>(".overflow-x-auto")!;
	row.scrollLeft = row.scrollWidth;
	await expect.poll(() => picker("#123456")).toBeTruthy();
	expect(target.querySelectorAll("button[aria-haspopup=dialog]").length).toBeLessThan(128);
	const last = picker("#123456")!;
	expect(last.getBoundingClientRect().right).toBeLessThanOrEqual(
		row.getBoundingClientRect().right + 1
	);
	await userEvent.click(last);
	const dialog = page.getByRole("dialog", { name: "Edit color" });
	await dialog.getByRole("textbox", { name: "Hex color" }).fill("#334455");
	await userEvent.keyboard("{Enter}");
	expect(text()).toBe(css.replace("#123456", "#334455"));
});

it("keeps swatches and their spacing in place while typing on another line", async () => {
	const { target } = openEditor("/* x */\na { color: #abc; background: #123456; }");
	const swatch = page.getByRole("button", { name: "Edit #abc on line 2" });
	await expect.element(swatch).toBeVisible();
	const button = swatch.element();
	const root = target.querySelector("diffs-container")!.shadowRoot!;
	await expect.poll(() => root.querySelector('span[style*="--diffs-token"]')).toBeTruthy();
	await userEvent.click(root.querySelector('[data-content] > [data-line="1"] > :last-child')!);
	await userEvent.keyboard("w");
	await new Promise(requestAnimationFrame);
	await new Promise(requestAnimationFrame);
	let changes = 0;
	new MutationObserver((records) => (changes += records.length)).observe(root, {
		subtree: true,
		attributeFilter: ["data-swatch-space"]
	});
	for (const key of "xyz") {
		await userEvent.keyboard(key);
		await new Promise(requestAnimationFrame);
	}
	await new Promise(requestAnimationFrame);
	expect(changes).toBe(0);
	expect(root.querySelectorAll("[data-swatch-space]")).toHaveLength(2);
	expect(swatch.element()).toBe(button);
});

it("scrolls a plain editor's frame to the caret", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	const text = Array.from({ length: 100 }, (_, i) => `line ${i}`).join("\n");
	const component = mount(PierreEditor, { target, props: { name: "notes.txt", contents: text } });
	onTestFinished(async () => {
		await unmount(component);
		target.remove();
	});
	const host = target.querySelector("diffs-container")!;
	await expect.poll(() => host.shadowRoot?.querySelector("[contenteditable=true]")).toBeTruthy();
	component.jumpTo(text.length);
	const frame = host.parentElement!.getBoundingClientRect();
	const firstLine = host.shadowRoot!.querySelector('[data-content] > [data-line="1"]')!;
	await expect.poll(() => firstLine.getBoundingClientRect().bottom).toBeLessThan(frame.top);
	const caret = host.shadowRoot!.querySelector("[data-caret]")!.getBoundingClientRect();
	expect(caret.top).toBeGreaterThanOrEqual(frame.top);
	expect(caret.bottom).toBeLessThanOrEqual(frame.bottom + 1);
});

it("reports the live caret and keeps a click-to-edit insertion on Pierre's undo stack", async () => {
	const css = "/* before */";
	const append = "\n.tngl-button { color: red; }";
	let caret: number | undefined;
	const { component, target, text } = openEditor(css, (value) => (caret = value));
	await expect
		.poll(() =>
			target
				.querySelector("diffs-container")
				?.shadowRoot?.querySelector("[contenteditable=true]")
		)
		.toBeTruthy();
	component.jumpTo(css.length + 1, append);
	await expect.poll(() => caret).toBe(css.length + 1);
	await userEvent.keyboard("{ArrowRight}");
	await expect.poll(() => caret).toBe(css.length + 2);
	expect(text()).toBe(css + append);
	component.jumpTo(3);
	await expect.poll(() => caret).toBe(3);
	const mod = navigator.platform.includes("Mac") ? "Meta" : "Control";
	await userEvent.keyboard(`{${mod}>}z{/${mod}}`);
	expect(text()).toBe(css);
	await userEvent.keyboard(`{${mod}>}{Shift>}z{/Shift}{/${mod}}`);
	expect(text()).toBe(css + append);
});

it("keeps the painted caret on the edited glyph after the font size changes", async () => {
	const line = "\t--radius-md: 0.75rem; /* corners */";
	const prefix = ":root {\n" + "/* line */\n".repeat(29);
	let caret: number | undefined;
	const { target, text } = openEditor(prefix + line, (offset) => (caret = offset));
	const host = target.querySelector<HTMLElement>("diffs-container")!;
	const token = () =>
		host.shadowRoot!.querySelector<HTMLElement>('[data-line="31"] [data-char="14"]');
	await expect.poll(() => token()?.textContent).toBe("0.75");
	host.style.setProperty("--diffs-font-size", "12px");
	const scroll = host.parentElement!;
	scroll.style.maxHeight = "180px";
	scroll.scrollTop = scroll.scrollHeight;
	const number = token()!;
	await userEvent.click(number, {
		position: {
			x: textBoundary(number, 1) - number.getBoundingClientRect().left,
			y: number.offsetHeight / 2
		}
	});
	await expect.poll(() => caret).toBe(prefix.length + 15);
	await expect.poll(() => caretError(token()!, 1)).toBeLessThan(1);
	await userEvent.keyboard("{Backspace}");
	expect(text()).toBe(prefix + line.replace("0.75", ".75"));
	await expect.poll(() => caretError(token()!, 0)).toBeLessThan(1);
	await userEvent.keyboard("{ArrowRight}8");
	expect(text()).toBe(prefix + line.replace("0.75", ".875"));
});

it("places edits and selection edges at the rendered token boundaries", async () => {
	const line = "  --color-syntax-function: #004bd9; /* functions */";
	const prefix = ":root {\n" + "/* line */\n".repeat(13);
	const { target, text } = openEditor(prefix + line);
	const host = target.querySelector<HTMLElement>("diffs-container")!;
	host.style.zoom = "1.25";
	const root = host.shadowRoot!;
	const comment = () =>
		root.querySelector<HTMLElement>('[data-content] > [data-line="15"] > :last-child')!;
	await expect.poll(() => comment()?.textContent).toBe("/* functions */");
	const style = document.createElement("style");
	style.textContent = `
		[data-line] { font-family: Arial, sans-serif; letter-spacing: -0.5px; }
		[data-line] > :last-child { font-weight: bold; font-style: italic; }
	`;
	root.append(style);
	await userEvent.click(comment(), {
		position: {
			x: textBoundary(comment(), 3) - comment().getBoundingClientRect().left,
			y: comment().offsetHeight / 2
		}
	});
	await expect.poll(() => caretError(comment(), 3)).toBeLessThan(1);
	await userEvent.keyboard("{End}");
	const end = "/* functions */".length;
	await expect.poll(() => caretError(comment(), end)).toBeLessThan(1);
	await userEvent.keyboard("{ArrowLeft}{ArrowLeft}");
	await expect.poll(() => caretError(comment(), end - 2)).toBeLessThan(1);
	await userEvent.keyboard("{Shift>}{ArrowLeft}{/Shift}");
	const selection = () => root.querySelector("[data-selection-range]")?.getBoundingClientRect();
	await expect.poll(selection).toBeTruthy();
	const selected = selection()!;
	expect(Math.abs(selected.left - textBoundary(comment(), end - 3))).toBeLessThan(1);
	expect(Math.abs(selected.right - textBoundary(comment(), end - 2))).toBeLessThan(1);
	await userEvent.keyboard("!");
	expect(text()).toBe(prefix + line.replace(" */", "!*/"));
	await expect.poll(() => caretError(comment(), end - 2)).toBeLessThan(1);
	await userEvent.keyboard("{Backspace}");
	expect(text()).toBe(prefix + line.replace(" */", "*/"));
	await expect.poll(() => caretError(comment(), end - 3)).toBeLessThan(1);
});
