import { expect, it } from "vitest";
import { render } from "svelte/server";
import DiffCodeView from "#lib/components/repo/DiffCodeView.svelte";

it("only renders the renderer’s markup into the diff shadow root", () => {
	const file = {
		key: "hello.ts",
		name: "hello.ts",
		kind: "change" as const,
		stat: { insertions: 1, deletions: 1 },
		prerenderedHTML: "<b>file metadata</b>"
	};
	const props = { files: [file], entry: () => undefined };
	const ordinary = render(DiffCodeView, { props }).body;
	expect(ordinary).not.toContain(file.prerenderedHTML);
	expect(ordinary).not.toContain("shadowrootmode");
	const preview = render(DiffCodeView, {
		props: { ...props, ssrHTML: new Map([[file.key, "<pre>highlighted</pre>"]]) }
	}).body;
	const shadow = preview.match(/<template shadowrootmode="open">([\s\S]*?)<\/template>/)?.[1];
	expect(shadow).toContain("<pre>highlighted</pre>");
	expect(preview).not.toContain(file.prerenderedHTML);
});
