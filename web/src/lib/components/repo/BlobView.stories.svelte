<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import BlobView from "#lib/components/repo/BlobView.svelte";
	import { isMac } from "#lib/components/ui/keyLabels.ts";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import {
		codeBlob,
		codeLineCount,
		markdownBlob,
		racketBlob
	} from "#lib/components/repo/BlobView.samples.ts";

	type PlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "canvasElement" | "userEvent"
	>;

	// pierre renders inside a shadow root, findByText cannot see the code
	const shadowText = (canvasElement: HTMLElement) =>
		canvasElement.querySelector("diffs-container")?.shadowRoot?.textContent ?? "";

	const showsCode = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText("main.ts")).toBeVisible();
		await expect(canvas.getByText(`${codeLineCount} lines`)).toBeVisible();
		await expect(canvas.getByTitle("main")).toHaveTextContent("main");
		await expect(canvas.getByText("TypeScript")).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Download" })).toBeVisible();
		await waitFor(() =>
			expect(shadowText(canvasElement)).toContain(
				'onError: (error) => logger.error({ error }, "request failed")'
			)
		);
	};

	const { Story } = defineMeta({
		title: "Repo/BlobView",
		component: BlobView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			rawHref: "/alice/tangled/raw/main/src/main.ts",
			blob: codeBlob,
			markup: { repo: "alice/tangled", ref: "main", host: "tangled.org" },
			language: "TypeScript"
		}
	});
</script>

<Story name="Code file" play={showsCode} />

<Story
	name="Find in file"
	play={async ({ canvas, userEvent }: PlayContext) => {
		await userEvent.keyboard(isMac() ? "{Meta>}f{/Meta}" : "{Control>}f{/Control}");
		const input = canvas.getByRole("searchbox", { name: "Find in file" });
		await waitFor(() => expect(input).toHaveFocus());
		const native = new KeyboardEvent("keydown", {
			key: "f",
			metaKey: true,
			ctrlKey: true,
			bubbles: true,
			cancelable: true
		});
		input.dispatchEvent(native);
		await expect(native.defaultPrevented).toBe(false);
		await userEvent.type(input, "router.get");
		await waitFor(() => expect(canvas.getAllByText("1/3")[0]).toBeVisible());
		await waitFor(() => expect(CSS.highlights.get("line-search")?.size).toBe(3));
		await userEvent.keyboard("{Enter}");
		await expect(canvas.getAllByText("2/3")[0]).toBeVisible();
		await userEvent.keyboard("{Escape}");
		await waitFor(() => expect(canvas.queryByRole("searchbox")).toBeNull());
		await expect(CSS.highlights.has("line-search")).toBe(false);
	}}
/>

<Story
	name="Racket file"
	args={{
		rawHref: "/alice/tangled/raw/main/deta-lib/private/query.rkt",
		blob: racketBlob,
		language: "Racket"
	}}
	play={async ({ canvasElement }: PlayContext) => {
		await waitFor(() =>
			expect(shadowText(canvasElement)).toContain("(struct query (sql params)")
		);
	}}
/>

<Story
	name="Markdown rendered"
	args={{ blob: markdownBlob }}
	play={async ({ canvas, canvasElement, userEvent }: PlayContext) => {
		await expect(
			await canvas.findByRole("heading", { level: 1, name: /Tangled/ })
		).toBeVisible();
		await expect(canvas.getByRole("link", { name: "spindle" })).toBeVisible();
		await userEvent.click(canvas.getByRole("radio", { name: "View source" }));
		await waitFor(() => expect(shadowText(canvasElement)).toContain("## Contributing"));
	}}
/>
<Story name="Markdown skeleton fixture" asChild>
	<Skeleton loading>
		<BlobView
			ownerHandle="alice"
			repoName="tangled"
			rawHref="/alice/tangled/raw/main/README.md"
			blob={markdownBlob}
			markup={{ repo: "alice/tangled", ref: "main", host: "tangled.org" }}
			language="Markdown"
		/>
	</Skeleton>
</Story>

<Story
	name="Image"
	args={{
		rawHref: "/alice/tangled/raw/main/assets/logo.png",
		blob: {
			...codeBlob,
			path: "assets/logo.png",
			kind: "image",
			sizeLabel: "18 kB",
			lines: null,
			contents: null
		}
	}}
	play={async ({ canvas }: PlayContext) => {
		const image = canvas.getByRole("img", { name: "assets/logo.png" });
		await expect(image).toHaveAttribute("src", "/alice/tangled/raw/main/assets/logo.png");
	}}
/>

<Story
	name="Binary unsupported"
	args={{
		blob: {
			...codeBlob,
			path: "assets/data.bin",
			kind: "other",
			lines: null,
			contents: null
		}
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(
			canvas.getByText("Previews are not supported for this file type.")
		).toBeVisible();
	}}
/>

<Story
	name="Submodule"
	args={{
		blob: {
			...codeBlob,
			path: "vendor/spindle",
			kind: "submodule",
			sizeLabel: null,
			lines: null,
			contents: null,
			submodule: { name: "spindle", url: "https://tangled.org/alice/spindle" }
		}
	}}
	play={async ({ canvas }: PlayContext) => {
		const link = canvas.getByRole("link", { name: "Open submodule" });
		await expect(link).toHaveAttribute("href", "https://tangled.org/alice/spindle");
		await expect(canvas.getByText(/This directory is a git submodule of/)).toBeVisible();
	}}
/>

<Story
	name="File too large"
	args={{
		rawHref: "/alice/tangled/raw/main/data/dump.sql",
		blob: {
			...codeBlob,
			path: "data/dump.sql",
			sizeLabel: "3.4 MB",
			lines: null,
			contents: null,
			fileTooLarge: true
		}
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText(/This file is too large to render/)).toBeVisible();
		await expect(canvas.getByRole("link", { name: "View raw" })).toHaveAttribute(
			"href",
			"/alice/tangled/raw/main/data/dump.sql"
		);
	}}
/>
