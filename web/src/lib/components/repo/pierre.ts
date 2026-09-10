// the css side of pierre theming lives in src/pierre.css

import {
	getSharedHighlighter,
	registerCustomCSSVariableTheme,
	type FileDiffOptions,
	type FileOptions,
	type VirtualFileMetrics
} from "@pierre/diffs";
import { browser } from "$app/environment";
import diffShadowCSS from "$lib/components/repo/pierreDiff.css?raw";
import type { WorkerPoolManager } from "@pierre/diffs/worker";

// pierre's two diff layouts, threaded from the ?diff= url param down to the
// FileDiff instances
export type DiffStyle = NonNullable<FileDiffOptions<undefined, undefined>["diffStyle"]>;

const PIERRE_THEME_NAME = "tangled";

registerCustomCSSVariableTheme(PIERRE_THEME_NAME, {
	// pierre.css defines the real tokens on diffs-container, these are just
	// fallbacks for the generated bindings
	background: "#ffffff",
	foreground: "#4c4f69",
	"token-comment": "#7c7f93",
	"token-string": "#40a02b",
	"token-string-expression": "#40a02b",
	"token-keyword": "#8839ef",
	"token-function": "#1e66f5",
	"token-constant": "#fe640b",
	"token-parameter": "#e64553",
	"token-punctuation": "#7c7f93",
	"token-link": "#1e66f5",
	"token-inserted": "#40a02b",
	"token-deleted": "#d20f39",
	"token-changed": "#df8e1d"
});

// pierre skips highlighting lines past 1e3 chars by default.
// lockfiles however do not care...
const PIERRE_TOKENIZE_MAX_LINE_LENGTH = 5000;

const PIERRE_BASE_OPTIONS = {
	theme: PIERRE_THEME_NAME,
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

// Pierre's CodeView accepts only a strict subset of Diff options.
export const pierreCodeViewOptions = (style: DiffStyle) => ({
	...PIERRE_BASE_OPTIONS,
	diffStyle: style,
	diffIndicators: "bars" as const,
	lineDiffType: "word-alt" as const,
	hunkSeparators: "line-info" as const,
	overflow: "scroll" as const,
	unsafeCSS: diffShadowCSS
});

export const pierreFileOptions = (wrap: boolean): FileOptions<undefined, undefined> => ({
	...PIERRE_BASE_OPTIONS,
	disableFileHeader: true,
	overflow: wrap ? "wrap" : "scroll"
});

export const prerenderFile = async (
	name: string,
	contents: string | null
): Promise<string | undefined> => {
	if (browser || contents === null) return undefined;
	const { preloadFile } = await import("@pierre/diffs/ssr");
	const { prerenderedHTML } = await preloadFile({
		file: { name, contents },
		options: pierreFileOptions(false)
	});
	return prerenderedHTML;
};

// lazy dynamic imports: pierre's worker bundle trips vite's dev dependency optimizer
let workerPool: WorkerPoolManager | undefined;
let workerPoolFailed = false;
let workerPoolPromise: Promise<WorkerPoolManager | undefined> | undefined;

const createWorkerPool = async (): Promise<WorkerPoolManager | undefined> => {
	try {
		const [{ getOrCreateWorkerPoolSingleton }, { default: PierreWorker }] = await Promise.all([
			import("@pierre/diffs/worker"),
			import("@pierre/diffs/worker/worker.js?worker")
		]);
		workerPool = getOrCreateWorkerPoolSingleton({
			poolOptions: {
				workerFactory: () => new PierreWorker(),
				poolSize: Math.max(2, Math.min(4, (navigator.hardwareConcurrency ?? 4) - 1)),
				totalASTLRUCacheSize: 24
			},
			highlighterOptions: {
				theme: PIERRE_THEME_NAME,
				useTokenTransformer: false,
				lineDiffType: "word-alt",
				maxLineDiffLength: 1000,
				tokenizeMaxLineLength: PIERRE_TOKENIZE_MAX_LINE_LENGTH,
				preferredHighlighter: "shiki-js",
				langs: []
			}
		});
	} catch {
		workerPoolFailed = true;
	}
	return workerPool;
};

export const getPierreWorkerPool = (): Promise<WorkerPoolManager | undefined> => {
	if (!browser) return Promise.resolve(workerPool);

	if (workerPoolFailed) {
		workerPoolFailed = false;
		workerPoolPromise = undefined;
	}
	return (workerPoolPromise ??= createWorkerPool());
};

// a renderer with a missing language paints plain text first and swaps in
// the highlight, but only once the shared highlighter is up. before that the
// first render waits on the shiki import and paints nothing, so warm it here
if (browser) void getSharedHighlighter({ themes: [PIERRE_THEME_NAME], langs: [] });

export const PIERRE_VALIDATE_ITEM_HEIGHTS =
	import.meta.env.DEV && browser && new URLSearchParams(location.search).has("diffmetrics");

export const PIERRE_LINE_HEIGHT = 21;
export const PIERRE_HUNK_LINE_COUNT = 50;

export const PIERRE_ITEM_METRICS: Partial<VirtualFileMetrics> = {
	lineHeight: PIERRE_LINE_HEIGHT,
	hunkLineCount: PIERRE_HUNK_LINE_COUNT,
	hunkSeparatorHeight: PIERRE_LINE_HEIGHT,
	spacing: 0
};
