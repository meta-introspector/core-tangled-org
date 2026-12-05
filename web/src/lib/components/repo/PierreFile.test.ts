import { render } from "svelte/server";
import { describe, expect, it } from "vitest";
import PierreFile from "#lib/components/repo/PierreFile.svelte";

const markup = async (contents: string | null): Promise<string> => {
	const { body } = await render(PierreFile, { props: { name: "notes.txt", contents } });
	return body;
};

describe("PierreFile SSR", () => {
	it("uses declarative shadow markup instead of a skeleton for a prerendered file", async () => {
		const html = await markup("hello\n");
		expect(html).toContain('<template shadowrootmode="open">');
		expect(html).toContain("data-dehydrated");
		expect(html).not.toContain("bone-pulse");
	});

	it.each([
		{ reason: "over the render limit", contents: "x".repeat(24 * 1024 + 1) },
		{ reason: "not available", contents: null }
	])("shows a skeleton when the source is $reason", async ({ contents }) => {
		const html = await markup(contents);
		expect(html).not.toContain("shadowrootmode");
		expect(html).toContain("bone-pulse");
		expect(html.match(/border-right:1px solid var\(--color-border-default\)/g)).toHaveLength(
			34
		);
	});
});
