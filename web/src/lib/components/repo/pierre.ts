// the css side of pierre theming lives in src/pierre.css

import type { FileDiffOptions, FileOptions, VirtualFileMetrics } from "@pierre/diffs";
import { browser } from "$app/env";
import { canRenderInPage, renderedInPage, textCheck, type RepoBlobView } from "#lib/api/blob.ts";
import diffShadowCSS from "#lib/components/repo/pierreDiff.css?inline";
import { remToPx } from "#lib/rem.ts";
import { baseName } from "#lib/components/repo/urls.ts";
import { freshBudget, renderOnServer, type SsrBudget } from "#lib/ssr/render.ts";
import { getSharedHighlighter, SYNTAX_THEME_NAME } from "#lib/syntax.ts";
import type { WorkerPoolManager } from "@pierre/diffs/worker";
import type { Fetch } from "#lib/fetch.ts";

// pierre's two diff layouts, threaded from the ?diff= url param down to the
// FileDiff instances
export type DiffStyle = NonNullable<FileDiffOptions<undefined, undefined>["diffStyle"]>;

// pierre stops highlighting after 1000 characters, lockfiles often run longer
const PIERRE_TOKENIZE_MAX_LINE_LENGTH = 5000;

const PIERRE_BASE_OPTIONS = {
	theme: SYNTAX_THEME_NAME,
	themeType: "system",
	tokenizeMaxLineLength: PIERRE_TOKENIZE_MAX_LINE_LENGTH
} as const;

// pierre's core stylesheet reaches a container two ways: the `diffs-container`
// custom element adopts it in its constructor, but bails when the element already
// has a shadow root — which an ssr'd `<template shadowrootmode>` gives it — and the
// ssr preloads embed it as a `<style data-core-css>` child instead. so clearing
// every child of an ssr'd shadow root leaves each later client render unstyled:
// pierre rebuilds the <pre> but never re-emits core css for a managed container.
// one sheet covers unified, split and wrap, so the ssr'd one stays correct.
export const clearPierreRender = (host: HTMLElement): void => {
	for (const node of [...(host.shadowRoot?.children ?? [])])
		if (node instanceof HTMLPreElement) node.remove();
};

// pierre's empty lines hold a lone newline, hence the "" case
const renderedText = (host: HTMLElement): string =>
	Array.from(host.shadowRoot?.querySelectorAll("[data-content] > [data-line]") ?? [], (line) =>
		line.textContent === "\n" ? "" : (line.textContent ?? "")
	).join("\n");

export const pageText = async (
	host: HTMLElement,
	check: string,
	rawHref: string,
	fetch: Fetch = globalThis.fetch
): Promise<string> => {
	const text = renderedText(host);
	if (textCheck(text) === check) return text;
	const response = await fetch(rawHref);
	const raw = response.ok ? await response.text() : null;
	// raw follows the ref, which can move after render, hence the check
	if (raw === null || textCheck(raw) !== check) throw new Error("file text unavailable");
	return raw;
};

// Pierre's CodeView accepts only a strict subset of Diff options.
export const pierreCodeViewOptions = (style: DiffStyle, wrap: boolean = false) => ({
	...PIERRE_BASE_OPTIONS,
	diffStyle: style,
	diffIndicators: "bars" as const,
	lineDiffType: "word-alt" as const,
	hunkSeparators: "line-info" as const,
	overflow: wrap ? ("wrap" as const) : ("scroll" as const),
	unsafeCSS: diffShadowCSS
});

export const PIERRE_SELECTION_CSS =
	"::selection { background-color: var(--color-background-info-subtle-hover); }";

export const pierreFileOptions = (wrap: boolean): FileOptions<undefined, undefined> => ({
	...PIERRE_BASE_OPTIONS,
	disableFileHeader: true,
	overflow: wrap ? "wrap" : "scroll"
});

// null means the browser highlights it
export const prerenderFile = (
	budget: SsrBudget,
	name: string,
	contents: string | null
): Promise<string | null> =>
	contents === null
		? Promise.resolve(null)
		: renderOnServer(budget, {
				kind: "file",
				name,
				contents,
				options: pierreFileOptions(false)
			});

// the page data drops the text, so mark a blob only when the server really highlighted it
export const highlightedInPage = async (blob: RepoBlobView): Promise<RepoBlobView> => {
	if (!canRenderInPage(blob)) return blob;
	const html = await prerenderFile(freshBudget(), baseName(blob.path), blob.contents);
	return html === null ? blob : renderedInPage(blob);
};

// lazy dynamic imports: pierre's worker bundle trips vite's dev dependency optimizer
let workerPoolPromise: Promise<WorkerPoolManager | undefined> | undefined;
let terminateWorkerPool: (() => void) | undefined;
let consumers = 0;
let idleTimer: ReturnType<typeof setTimeout> | undefined;

const POOL_IDLE_MS = 1000;

const poolSize = (): number =>
	matchMedia("(pointer: coarse)").matches
		? 1
		: Math.max(2, Math.min(4, (navigator.hardwareConcurrency ?? 4) - 1));

const createWorkerPool = async (): Promise<WorkerPoolManager | undefined> => {
	try {
		const [
			{ getOrCreateWorkerPoolSingleton, terminateWorkerPoolSingleton },
			{ default: PierreWorker }
		] = await Promise.all([
			import("@pierre/diffs/worker"),
			import("@pierre/diffs/worker/worker.js?worker")
		]);
		const pool = getOrCreateWorkerPoolSingleton({
			poolOptions: {
				workerFactory: () => new PierreWorker(),
				poolSize: poolSize(),
				totalASTLRUCacheSize: 24
			},
			highlighterOptions: {
				theme: SYNTAX_THEME_NAME,
				useTokenTransformer: false,
				lineDiffType: "word-alt",
				maxLineDiffLength: 1000,
				tokenizeMaxLineLength: PIERRE_TOKENIZE_MAX_LINE_LENGTH,
				langs: []
			}
		});
		terminateWorkerPool = terminateWorkerPoolSingleton;
		return pool;
	} catch {
		workerPoolPromise = undefined;
		return undefined;
	}
};

const shutDownWorkerPool = () => {
	terminateWorkerPool?.();
	terminateWorkerPool = undefined;
	workerPoolPromise = undefined;
};

export const retainPierreWorkerPool = (): {
	pool: Promise<WorkerPoolManager | undefined>;
	release: () => void;
} => {
	if (!browser) return { pool: Promise.resolve(undefined), release: () => {} };

	consumers++;
	clearTimeout(idleTimer);
	let released = false;
	return {
		pool: (workerPoolPromise ??= createWorkerPool()),
		release: () => {
			if (released) return;
			released = true;
			if (--consumers > 0) return;
			idleTimer = setTimeout(shutDownWorkerPool, POOL_IDLE_MS);
		}
	};
};

// without this warmup pierre's first render of a missing language is blank
if (browser) void getSharedHighlighter({ themes: [SYNTAX_THEME_NAME], langs: [] });

export const PIERRE_VALIDATE_ITEM_HEIGHTS =
	import.meta.env.DEV && browser && new URLSearchParams(location.search).has("diffmetrics");

export const PIERRE_LINE_HEIGHT = remToPx(1.25);
export const PIERRE_HUNK_LINE_COUNT = 50;

export const PIERRE_ITEM_METRICS: Partial<VirtualFileMetrics> = {
	lineHeight: PIERRE_LINE_HEIGHT,
	hunkLineCount: PIERRE_HUNK_LINE_COUNT,
	hunkSeparatorHeight: PIERRE_LINE_HEIGHT,
	spacing: 0
};
