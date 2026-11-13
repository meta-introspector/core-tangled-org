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
		fileTooLarge: false,
		defaultView: "code",
		submodule: null,
		lastCommit
	};

	const racketContents = `#lang racket/base

(require racket/contract/base
         racket/string)

(provide
 (contract-out
  [query? (-> any/c boolean?)]
  [make-query (-> string? (listof any/c) query?)]
  [query->sql (-> query? string?)]))

(struct query (sql params)
  #:transparent)

(define (make-query sql params)
  (query (string-trim sql) params))

(define (query->sql q)
  (for/fold ([sql (query-sql q)])
            ([_ (in-list (query-params q))]
             [i (in-naturals 1)])
    (string-replace sql "?" (format "$~a" i) #:all? #f)))
`;

	const racketBlob: RepoBlobView = {
		...codeBlob,
		path: "deta-lib/private/query.rkt",
		sizeLabel: "512 B",
		lines: racketContents.trimEnd().split("\n").length,
		contents: racketContents
	};

	// skeleton capture needs headings, wrapping prose, and link lists
	const markdownContents = `# Tangled

https://tangled.org

The next-generation social coding platform.

## Overview

This monorepo contains the majority of Tangled's open source code. Notably, it
includes:

* [knot](https://tangled.org/tangled.org/core/tree/master/knot2) for git hosting and operations,
* [spindle](https://tangled.org/tangled.org/core/tree/master/spindle) for continuous integration,
* [bobbin](https://tangled.org/tangled.org/core/tree/master/bobbin), the indexing service,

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
		ref: "master",
		path: "readme.md",
		kind: "markup",
		sizeLabel: "1.4 kB",
		lines: markdownContents.trimEnd().split("\n").length,
		contents: markdownContents,
		defaultView: "rendered",
		lastCommit: {
			hash: "a6c5b3055d2e8f41c7a9b0e3d6f12c84b7e9a015",
			shortHash: "a6c5b305",
			subject: "readme: update readme links",
			body: "",
			authorName: "Seongmin Lee",
			authorEmail: "git@boltless.me",
			when: "2026-10-30T12:00:00Z"
		}
	};

	const flakeContents = `{
  description = "atproto github";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-26.05";
    microvm = {
      url = "github:microvm-nix/microvm.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    gomod2nix = {
      url = "github:nix-community/gomod2nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flake-compat = {
      url = "https://git.lix.systems/lix-project/flake-compat/archive/main.tar.gz";
      flake = false;
    };
    indigo = {
      url = "github:oppiliappan/indigo";
      flake = false;
    };
    timeless-fonts-src = {
      url = "https://media.timeless.co/type/Timeless-Type-Family-1.094.zip";
      flake = false;
    };
    ibm-plex-mono-src = {
      url = "https://github.com/IBM/plex/releases/download/%40ibm%2Fplex-mono%401.1.0/ibm-plex-mono.zip";
      flake = false;
    };
    sqlite-lib-src = {
      url = "https://sqlite.org/2024/sqlite-amalgamation-3450100.zip";
      flake = false;
    };
    fetch-tangled = {
      url = "git+https://tangled.org/isabelroses.com/fetch-tangled";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # the stable pds refuses oauth when it shares a site with the web, as dev hostnames do
    nixpkgs-pds.url = "github:nixos/nixpkgs/nixos-unstable";
    # hydrant has to match go.mod, hydrant-dev follows main
    hydrant-dev = {
      url = "git+https://tangled.org/ptr.pet/hydrant";
      flake = false;
    };
    hydrant = {
      url = "git+https://tangled.org/ptr.pet/hydrant";
      flake = false;
    };
  };

  outputs = {
    self,
    nixpkgs,
    fenix,
    gomod2nix,
    indigo,
`;

	const flakeBlob: RepoBlobView = {
		ref: "master",
		path: "flake.nix",
		kind: "code",
		sizeLabel: "33 kB",
		lines: 864,
		contents: flakeContents,
		fileTooLarge: false,
		defaultView: "code",
		submodule: null,
		lastCommit: {
			hash: "e13c98e3a7d24f6b1c0e8a95d3f7b2c4e6a1d809",
			shortHash: "e13c98e3",
			subject: "nix: add rustc to cargo-nix app runtime inputs",
			body: "",
			authorName: "nasso",
			authorEmail: "nasso@tangled.org",
			when: "2026-11-09T12:00:00Z"
		}
	};

	type PlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "canvasElement" | "userEvent"
	>;

	// pierre renders inside a shadow root, findByText cannot see the code
	const shadowText = (canvasElement: HTMLElement) =>
		canvasElement.querySelector("diffs-container")?.shadowRoot?.textContent ?? "";

	const showsCode = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText("flake.nix")).toBeVisible();
		await expect(canvas.getByText("864 lines")).toBeVisible();
		await expect(canvas.getByTitle("master")).toHaveTextContent("master");
		await expect(canvas.getByText("Nix")).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Download" })).toBeVisible();
		await waitFor(() =>
			expect(shadowText(canvasElement)).toContain('description = "atproto github";')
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

<Story
	name="Code file"
	args={{
		ownerHandle: "tangled.org",
		repoName: "core",
		rawHref: "/tangled.org/core/raw/master/flake.nix",
		blob: flakeBlob,
		markup: { repo: "tangled.org/core", ref: "master", host: "tangled.org" },
		language: "Nix"
	}}
	play={showsCode}
/>

<Story
	name="Find in file"
	play={async ({ canvas, userEvent }: PlayContext) => {
		await userEvent.click(canvas.getByRole("button", { name: "Find in file" }));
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
	<div class="markdown-skeleton-fixture">
		<BlobView
			ownerHandle="tangled.org"
			repoName="core"
			rawHref="/tangled.org/core/raw/master/readme.md"
			blob={markdownBlob}
			markup={{ repo: "tangled.org/core", ref: "master", host: "tangled.org" }}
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
