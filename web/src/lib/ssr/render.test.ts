import { describe, expect, it } from "vitest";
import { renderOnServer, type RenderTask } from "#lib/ssr/render.ts";

const ctx = { repo: "ada.test/infra", ref: "main" };
const markup = (source: string): RenderTask => ({
	kind: "markup",
	source,
	mentions: undefined,
	ctx
});
const file = (contents: string): RenderTask => ({
	kind: "file",
	name: "example.txt",
	contents,
	options: {}
});
const budgetFor = (chars = 1024 * 1024) => ({ chars, html: 1024 * 1024 });

describe("renderOnServer", () => {
	it("renders within the page budget and spends it", async () => {
		const budget = budgetFor(9);
		expect(await renderOnServer(budget, markup("**a**"))).toContain("<strong>a</strong>");
		expect(budget.chars).toBe(4);
		expect(await renderOnServer(budget, markup("**b**"))).toBeNull();
		expect(await renderOnServer(budget, markup("_c_"))).toContain("<em>c</em>");
	});

	it("gives the characters back when no render comes back", async () => {
		const budget = { chars: 100, html: 3 };
		expect(await renderOnServer(budget, markup("**unrendered**"))).toBeNull();
		expect(budget.chars).toBe(100);
	});

	it("leaves a render whose html doesn't fit what's left of the page to the browser", async () => {
		const budget = { ...budgetFor(), html: 30 };
		expect(await renderOnServer(budget, markup("**a**"))).toBeNull();
		expect(budget.html).toBe(30);
		budget.html = 1_000;
		const html = await renderOnServer(budget, markup("**a**"));
		expect(budget.html).toBe(1_000 - (html?.length ?? 0));
		expect(html?.length).toBeGreaterThan(30);
	});

	it("leaves larger files to the browser without spending the page budget", async () => {
		const budget = budgetFor();
		const atCap = "x".repeat(16 * 1024);
		expect(await renderOnServer(budget, file(`${atCap}x`))).toBeNull();
		expect(budget).toEqual(budgetFor());
		expect(await renderOnServer(budget, file(atCap))).toContain(atCap);
	});

	it("keeps a higher cap for markup", async () => {
		const budget = budgetFor();
		const atCap = "x".repeat(256 * 1024);
		expect(await renderOnServer(budget, markup(`${atCap}x`))).toBeNull();
		expect(budget).toEqual(budgetFor());
		expect(await renderOnServer(budget, markup(atCap))).toContain(atCap);
	});
});
