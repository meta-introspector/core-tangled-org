<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import type { RepoBlobView } from "#lib/api/blob.ts";
	import BlobView from "#lib/components/repo/BlobView.svelte";

	const lastCommit = {
		hash: "0123456789abcdef0123456789abcdef01234567",
		shortHash: "01234567",
		subject: "add the blob view",
		body: "",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when: "2026-07-28T09:00:00Z"
	};

	const codeContents = `import { serve } from "#lib/components/repo/server";
import { createRouter, type Router } from "#lib/components/repo/router";
import { logger } from "#lib/components/repo/logger";

interface ServerOptions {
	port: number;
	development: boolean;
}

const configureRoutes = (router: Router) => {
	router.get("/health", () => ({ status: "ok" }));
	router.get("/repos/:did", ({ did }) => loadRepo(did));
	router.get("/repos/:did/records", ({ did, query }) => listRecords(did, query));

	router.post("/repos/:did/index", async ({ did, body }) => {
		const result = await indexRepo(did, body.cursor);
		return { indexed: result.records, cursor: result.cursor };
	});
};

const options: ServerOptions = {
	port: Number(process.env.PORT ?? 5555),
	development: process.env.NODE_ENV !== "production"
};

const router = createRouter({ logger });
configureRoutes(router);

serve({
	...options,
	fetch: router.fetch,
	onError: (error) => logger.error({ error }, "request failed")
});
`;
	const codeLineCount = codeContents.trimEnd().split("\n").length;

	const codeBlob: RepoBlobView = {
		ref: "main",
		path: "web/src/main.ts",
		kind: "code",
		sizeLabel: "1.2 kB",
		lines: codeLineCount,
		contents: codeContents,
		renderedHtml: null,
		fileTooLarge: false,
		defaultView: "code",
		submodule: null,
		lastCommit
	};

	// skeleton capture needs headings, wrapping prose, and link lists
	const markdownContents = `# Tangled

https://tangled.org

The next-generation social coding platform.

## Overview

This monorepo contains the majority of Tangled's open source code. Notably, it
includes:

* the primary [appview](https://tangled.org/tangled.org/core/tree/master/appview) service,
* [knotserver](https://tangled.org/tangled.org/core/tree/master/knotserver) for git hosting and operations,
* [spindle](https://tangled.org/tangled.org/core/tree/master/spindle) for continuous integration,
* [bobbin](https://tangled.org/tangled.org/core/tree/master/bobbin), the API service,

... and more.

## Bugs

Please file any issues about this code or the hosted service on the [issue
tracker](https://tangled.org/tangled.org/core/issues). You may also use our
[Discord](https://chat.tangled.org) for the same.

## Security

If you've identified a security issue in Tangled, please email
[security@tangled.org](mailto:security@tangled.org) with the details!

## Contributing

PRs welcome! But please file a [proposal for bigger
changes](https://tangled.org/docs/contributing/guide/#proposals-for-bigger-changes).
We have strict [rules for commit
messages](https://tangled.org/docs/contributing/guide/#commit-guidelines) (or
skim \`git log\`).

We require a Developer Certificate of Origin (DCO) \`Signed-off-by:\` line in
commits. [Read more
here](https://tangled.org/docs/contributing/guide/#developer-certificate-of-origin-dco).

## Legal

The contents of this repository are licensed under MIT.
`;

	const markdownBlob: RepoBlobView = {
		...codeBlob,
		path: "readme.md",
		kind: "markup",
		sizeLabel: "1.4 kB",
		lines: markdownContents.trimEnd().split("\n").length,
		contents: markdownContents,
		renderedHtml: `<h1 id="tangled">Tangled <a class="anchor" href="#tangled">#</a></h1>
<p><a href="https://tangled.org" rel="nofollow noopener noreferrer">https://tangled.org</a></p>
<p>The next-generation social coding platform.</p>
<h2 id="overview">Overview <a class="anchor" href="#overview">#</a></h2>
<p>This monorepo contains the majority of Tangled's open source code. Notably, it
includes:</p>
<ul>
<li>the primary <a href="https://tangled.org/tangled.org/core/tree/master/appview" rel="nofollow noopener noreferrer">appview</a> service,</li>
<li><a href="https://tangled.org/tangled.org/core/tree/master/knotserver" rel="nofollow noopener noreferrer">knotserver</a> for git hosting and operations,</li>
<li><a href="https://tangled.org/tangled.org/core/tree/master/spindle" rel="nofollow noopener noreferrer">spindle</a> for continuous integration,</li>
<li><a href="https://tangled.org/tangled.org/core/tree/master/bobbin" rel="nofollow noopener noreferrer">bobbin</a>, the API service,</li>
</ul>
<p>... and more.</p>
<h2 id="bugs">Bugs <a class="anchor" href="#bugs">#</a></h2>
<p>Please file any issues about this code or the hosted service on the <a href="https://tangled.org/tangled.org/core/issues" rel="nofollow noopener noreferrer">issue
tracker</a>. You may also use our
<a href="https://chat.tangled.org" rel="nofollow noopener noreferrer">Discord</a> for the same.</p>
<h2 id="security">Security <a class="anchor" href="#security">#</a></h2>
<p>If you've identified a security issue in Tangled, please email
<a href="mailto:security@tangled.org" rel="nofollow noopener noreferrer">security@tangled.org</a> with the details!</p>
<h2 id="contributing">Contributing <a class="anchor" href="#contributing">#</a></h2>
<p>PRs welcome! But please file a <a href="https://tangled.org/docs/contributing/guide/#proposals-for-bigger-changes" rel="nofollow noopener noreferrer">proposal for bigger
changes</a>.
We have strict <a href="https://tangled.org/docs/contributing/guide/#commit-guidelines" rel="nofollow noopener noreferrer">rules for commit
messages</a> (or
skim <code>git log</code>).</p>
<p>We require a Developer Certificate of Origin (DCO) <code>Signed-off-by:</code> line in
commits. <a href="https://tangled.org/docs/contributing/guide/#developer-certificate-of-origin-dco" rel="nofollow noopener noreferrer">Read more
here</a>.</p>
<h2 id="legal">Legal <a class="anchor" href="#legal">#</a></h2>
<p>The contents of this repository are licensed under MIT.</p>`,
		defaultView: "rendered"
	};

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
		await expect(canvas.getByRole("link", { name: "Browse main" })).toBeVisible();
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
			language: "TypeScript"
		}
	});
</script>

<Story name="Code file" play={showsCode} />

<Story
	name="Markdown rendered"
	args={{ blob: markdownBlob }}
	play={async ({ canvas, canvasElement, userEvent }: PlayContext) => {
		await expect(canvas.getByRole("heading", { level: 1, name: /Tangled/ })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "spindle" })).toBeVisible();
		await userEvent.click(canvas.getByRole("radio", { name: "View source" }));
		await waitFor(() => expect(shadowText(canvasElement)).toContain("## Contributing"));
	}}
/>
<Story name="Markdown skeleton fixture" asChild>
	<div class="markdown-skeleton-fixture">
		<BlobView
			ownerHandle="alice"
			repoName="tangled"
			rawHref="/alice/tangled/raw/main/README.md"
			blob={markdownBlob}
			language="Markdown"
		/>
	</div>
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
		const link = canvas.getByRole("link", { name: "https://tangled.org/alice/spindle" });
		await expect(link).toBeVisible();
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
		await expect(canvas.getByRole("link", { name: "View raw." })).toHaveAttribute(
			"href",
			"/alice/tangled/raw/main/data/dump.sql"
		);
	}}
/>

<style>
	/* anonymous bars need tighter rhythm than text to group as sections */
	.markdown-skeleton-fixture :global(.markup h1),
	.markdown-skeleton-fixture :global(.markup h2),
	.markdown-skeleton-fixture :global(.markup h3),
	.markdown-skeleton-fixture :global(.markup h4),
	.markdown-skeleton-fixture :global(.markup h5),
	.markdown-skeleton-fixture :global(.markup h6) {
		margin-top: 0.75rem;
		margin-bottom: 0.5rem;
	}

	.markdown-skeleton-fixture :global(.markup p),
	.markdown-skeleton-fixture :global(.markup blockquote),
	.markdown-skeleton-fixture :global(.markup ul),
	.markdown-skeleton-fixture :global(.markup ol),
	.markdown-skeleton-fixture :global(.markup pre),
	.markdown-skeleton-fixture :global(.markup table),
	.markdown-skeleton-fixture :global(.markup details) {
		margin-block: 0.5rem;
	}
</style>
