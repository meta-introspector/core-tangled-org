import { describe, expect, it, vi } from "vitest";
import { blobTransport, type RepoBlobView } from "#lib/api/blob.ts";
import { highlightedInPage } from "#lib/components/repo/pierre.ts";
import { render } from "#lib/ssr/pool.ts";
import type { RenderTask } from "#lib/ssr/render.ts";

vi.mock(import("node:os"), () => ({ availableParallelism: () => 1 }));

const markup = (source: string): RenderTask => ({
	kind: "markup",
	source,
	mentions: undefined,
	ctx: { repo: "ada.test/infra", ref: "main" }
});
const file = (contents: string): RenderTask => ({
	kind: "file",
	name: "example.txt",
	contents,
	options: {}
});
const schedule = (task: RenderTask) => render(task, 10_000);
const blob = (contents: string): RepoBlobView => ({
	ref: "main",
	path: "src/example.txt",
	kind: "code",
	sizeLabel: null,
	lines: 1,
	contents,
	fileTooLarge: false,
	defaultView: "code",
	submodule: null,
	lastCommit: null
});

describe("render pool on one core", () => {
	it("drops a new file when busy but still serves cached files and queued markup", async () => {
		const cached = file("cached highlight");
		const html = await schedule(cached);
		expect(html).toContain("cached highlight");

		const busy = schedule(markup("**busy**"));
		const fresh = file("fresh highlight");
		const shed = schedule(fresh);
		const hit = schedule(cached);
		const queued = schedule(markup("**queued**"));

		expect(await shed).toBeNull();
		expect(await hit).toBe(html);
		expect(await busy).toContain("<strong>busy</strong>");
		expect(await queued).toContain("<strong>queued</strong>");
		expect(await schedule(fresh)).toContain("fresh highlight");
	});

	it("can share a file highlight that already has a worker", async () => {
		const task = file("shared highlight");
		const [first, second] = await Promise.all([schedule(task), schedule(task)]);
		expect(first).toContain("shared highlight");
		expect(second).toBe(first);
	});

	it("keeps the text of a small file in the page data when its highlight was shed", async () => {
		const busy = schedule(markup("**occupied**"));
		const shed = await highlightedInPage(blob("shed highlight"));
		expect(blobTransport.encode(shed)).toBe(false);
		await busy;

		const rendered = await highlightedInPage(blob("shed highlight"));
		expect(blobTransport.encode(rendered)).toEqual([
			expect.objectContaining({ contents: null })
		]);
	});
});
