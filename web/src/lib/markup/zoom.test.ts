import { describe, expect, it } from "vitest";
import { renderMarkdown } from "#lib/markup/markdown.ts";
import type { MarkupContext } from "#lib/markup/paths.ts";

const ctx: MarkupContext = { repo: "ada.test/infra", ref: "main", host: "tangled.org" };
const buttons = (html: string) => html.match(/<button\b/g)?.length ?? 0;

describe("zoomable markup images", () => {
	it("puts an image outside a link in a button the keyboard can reach", async () => {
		const html = await renderMarkdown("![logo](https://example.com/a.png)", ctx);
		expect(html).toMatch(
			/<button type="button" data-zoom-image aria-label="View image"[^>]*><img [^>]*src="https:\/\/example.com\/a.png"[^>]*\/?><\/button>/
		);
	});

	it("leaves an image inside a link as part of the link", async () => {
		const html = await renderMarkdown(
			"[![badge](https://example.com/b.svg)](https://example.com)",
			ctx
		);
		expect(buttons(html)).toBe(0);
	});

	it("wraps a picture once, not each image inside it", async () => {
		const html = await renderMarkdown(
			'<picture><source srcset="https://example.com/a.png 2x"><img src="https://example.com/a.png"></picture>',
			ctx
		);
		expect(buttons(html)).toBe(1);
		expect(html).toMatch(/<button [^>]*><picture>[\s\S]*<\/picture><\/button>/);
	});

	it("never lets a button or its attributes through from the source", async () => {
		const html = await renderMarkdown(
			'<button data-zoom-image onclick="x()">hi</button> <span data-zoom-image>x</span>',
			ctx
		);
		expect(buttons(html)).toBe(0);
		expect(html).not.toContain("data-zoom-image");
	});
});
