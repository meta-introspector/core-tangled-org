import type { RepoBlobView } from "#lib/api/blob.ts";

export const lastCommit = {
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
export const codeLineCount = codeContents.trimEnd().split("\n").length;

export const codeBlob: RepoBlobView = {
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

export const racketBlob: RepoBlobView = {
	...codeBlob,
	path: "deta-lib/private/query.rkt",
	sizeLabel: "512 B",
	lines: racketContents.trimEnd().split("\n").length,
	contents: racketContents
};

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

export const markdownBlob: RepoBlobView = {
	...codeBlob,
	path: "readme.md",
	kind: "markup",
	sizeLabel: "1.4 kB",
	lines: markdownContents.trimEnd().split("\n").length,
	contents: markdownContents,
	defaultView: "rendered"
};
