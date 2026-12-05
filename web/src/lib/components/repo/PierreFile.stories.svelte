<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import { preloadFile } from "@pierre/diffs/ssr";
	import PierreFile from "#lib/components/repo/PierreFile.svelte";
	import { pageText, pierreFileOptions } from "#lib/components/repo/pierre.ts";
	import { textCheck } from "#lib/api/blob.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { codeFileContents } from "#storybook/codeFile.ts";

	// pierre renders into a shadow root, testing library cannot see through
	const rendersContents = async ({ canvasElement }: PlayContext<"canvasElement">) => {
		const host = canvasElement.querySelector("diffs-container");
		await expect(host?.shadowRoot).toBeTruthy();
		await waitFor(() =>
			expect(host?.shadowRoot?.textContent).toContain(
				'onError: (error) => logger.error({ error }, "request failed")'
			)
		);
		await waitFor(() =>
			expect(host?.shadowRoot?.querySelector("[data-diffs-header]")).toBeNull()
		);
		await waitFor(() => expect(canvasElement.querySelector(".bone-pulse")).toBeNull());
	};

	const hostile: Record<string, string> = {
		tabs: "\tx\t\ty\t\n",
		"trailing spaces": "a   \nb \n",
		nbsp: "a\u00a0b\u00a0\n",
		"zero width": "a\u200bb\u200c\u200d\ufeff\n",
		combining: "e\u0301 n\u0303\n",
		// svelte flags bidi controls even as escapes
		rtl: `\u05e9\u05dc\u05d5\u05dd ${String.fromCharCode(0x202e)}abc${String.fromCharCode(0x202c)} \u0645\u0631\u062d\u0628\u0627\n`,
		crlf: "a\r\nb\r\n",
		"lone cr": "a\rb\n",
		"cr mix": "a\r\nb\rc\n\r",
		"no final newline": "abc",
		empty: "",
		"only newlines": "\n\n\n",
		"long line": `${"x".repeat(20000)}\n`,
		"html-looking": "<script>alert(1)</" + "script>\n&amp; &lt; <!-- c --> </div>\n",
		"binary-ish": "a\u0000b\u0001\u001f\u007f\ufffd\n",
		"form feed": "a\fb\vc\n",
		"line separators": "a\u2028b\u2029c\u0085d\n",
		emoji: "\ud83d\ude00\ud83d\udc69\u200d\ud83d\udc69\u200d\ud83d\udc67\n"
	};

	const readBack = async (name: string, contents: string, raw: string) => {
		const { prerenderedHTML } = await preloadFile({
			file: { name, contents },
			options: pierreFileOptions(false)
		});
		const page = document.createElement("div");
		page.setHTMLUnsafe(
			`<diffs-container><template shadowrootmode="open">${prerenderedHTML}</template></diffs-container>`
		);
		let fetched = false;
		const fetchRaw = async () => {
			fetched = true;
			return new Response(raw);
		};
		const host = page.querySelector("diffs-container") as HTMLElement;
		const text = await pageText(host, textCheck(contents), "/raw", fetchRaw);
		return { text, fetched };
	};

	const { Story } = defineMeta({
		title: "Repo/PierreFile",
		component: PierreFile,
		tags: ["autodocs"],
		args: { name: "main.ts", contents: codeFileContents }
	});
</script>

<script lang="ts">
	let waitingContents = $state<string | null>(null);
</script>

<Story
	name="TypeScript file"
	parameters={{ bones: { class: "file-skeleton-fixture mx-md bg-background-default" } }}
	play={rendersContents}
/>

<Story
	name="Waiting for file text"
	asChild
	play={async (context) => {
		const { canvas, canvasElement, userEvent } = context;
		await waitFor(() => expect(canvasElement.querySelector(".bone-pulse")).toBeVisible());
		await userEvent.click(canvas.getByRole("button", { name: "Load file text" }));
		await rendersContents(context);
	}}
>
	<button type="button" onclick={() => (waitingContents = codeFileContents)}
		>Load file text</button
	>
	<PierreFile name="main.ts" contents={waitingContents} />
</Story>

<Story
	name="Wrapped"
	args={{
		wrap: true,
		contents: `${codeFileContents}const url = "https://example.com/" + "a-very-long-path-segment-".repeat(8);\n`
	}}
	play={async (context) => {
		await rendersContents(context);
		const host = context.canvasElement.querySelector("diffs-container");
		await waitFor(() =>
			expect(host?.shadowRoot?.querySelector("[data-overflow='wrap']")).toBeTruthy()
		);
		await waitFor(() =>
			expect(host?.shadowRoot?.querySelector("[data-line] span[style]")).toBeTruthy()
		);
	}}
/>

<Story
	name="Reads back server markup"
	play={async () => {
		const fellBack: string[] = [];
		for (const name of ["notes.txt", "main.ts", "page.html"]) {
			for (const [label, contents] of Object.entries(hostile)) {
				const { text, fetched } = await readBack(name, contents, contents);
				await expect(text, `${label} in ${name}`).toBe(contents);
				if (fetched) fellBack.push(label);
			}
		}
		// pierre drops carriage returns and the html parser mangles NUL
		await expect(new Set(fellBack)).toEqual(
			new Set(["crlf", "lone cr", "cr mix", "binary-ish"])
		);
		await expect(readBack("notes.txt", "a\r\nb\n", "a\r\nc\n")).rejects.toThrow();
	}}
/>

<style>
	/* keep the gutter geometry from the blob navigation capture */
	:global(.file-skeleton-fixture diffs-container) {
		--diffs-gap-style: 2px solid var(--diffs-bg);
		--diffs-scrollbar-gutter-override: 8px;
	}
</style>
