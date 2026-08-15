// the css side of pierre theming lives in src/pierre.css

import {
	getSharedHighlighter,
	registerCustomCSSVariableTheme,
	type FileDiffOptions,
	type FileOptions
} from "@pierre/diffs";
import { browser } from "$app/environment";

// pierre's two diff layouts. the ?diff= url param sets this value, which
// then passes down to the FileDiff instances
export type DiffStyle = NonNullable<FileDiffOptions<undefined>["diffStyle"]>;

// pierre's theming hook is a registered shiki css-variable theme. the token
// colors come from --diffs-token-* properties in pierre.css, and they flip
// with the media query. app.css's @utility must pin the name, or tailwind
// tree-shakes those rules away
export const PIERRE_THEME_NAME = "tangled";

registerCustomCSSVariableTheme(PIERRE_THEME_NAME, {
	// pierre.css defines the real tokens on diffs-container, and these are just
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

// pierre skips highlighting lines past 1e3 characters by default, but
// lockfiles often have longer lines, so this constant raises the limit
export const PIERRE_TOKENIZE_MAX_LINE_LENGTH = 5000;

// "line-info" separators carry pierre's "N unmodified lines" text, while bare
// "simple" separators show only "···"
export const PIERRE_SEPARATOR_CSS =
	// this sets the block gap to zero, so the diff sits flush against our own
	// file header. pierre's built-in header stays disabled
	":host{--diffs-gap-block:0}" +
	// this sets overflow to auto, so the bottom scrollbar appears only when a
	// line overflows
	":host{--diffs-overflow-override:auto}" +
	"[data-separator]{block-size:21px;font-size:14px;line-height:21px;" +
	"color:var(--diffs-fg-number-override,#9ca3af)}" +
	// this removes pierre's block gap, padding, and rounded chip, so the
	// separator reads as one full-width row
	'[data-separator="line-info"]{margin-block:0}' +
	'[data-unified] [data-separator="line-info"] [data-separator-wrapper]{padding-inline:0}' +
	'[data-gutter] [data-separator="line-info"] [data-separator-wrapper]{padding-left:0}' +
	// pierre makes the unified separator and the split additions bar full
	// width, but not the split deletions bar. that bar carries the count
	// text, and it clips inside the 44px gutter
	'[data-deletions] [data-gutter] [data-separator="line-info"] [data-separator-wrapper]{width:100cqi}' +
	'[data-separator="line-info"] [data-separator-content]{border-radius:0}' +
	'[data-separator="line-info"] [data-expand-button]{border-radius:0}' +
	'[data-additions] [data-gutter] [data-separator="line-info"] [data-separator-wrapper]{border-radius:0}' +
	"[data-separator-content]{justify-content:center}" +
	'[data-separator="simple"]{display:flex;align-items:center;justify-content:center}' +
	'[data-separator="simple"]::after{content:"···"}';

export const PIERRE_BASE_OPTIONS = {
	theme: PIERRE_THEME_NAME,
	themeType: "system",
	tokenizeMaxLineLength: PIERRE_TOKENIZE_MAX_LINE_LENGTH
} as const;

// the components and the ssr preloads share this option object, because the
// prerendered markup is adoptable only when the two sides build the same options
export const pierreDiffOptions = (style: DiffStyle): FileDiffOptions<undefined> => ({
	...PIERRE_BASE_OPTIONS,
	diffStyle: style,
	diffIndicators: "classic",
	lineDiffType: "word-alt",
	// a "line-info" separator makes the bar span the whole diff. a
	// "line-info-basic" separator never does, because its count text clips in the
	// 44px gutter cell
	hunkSeparators: "line-info",
	disableFileHeader: true,
	overflow: "scroll",
	unsafeCSS: PIERRE_SEPARATOR_CSS
});

// pierre's core stylesheet reaches a container in two ways. the `diffs-container`
// custom element normally adds it in its constructor. it skips that step when the
// element already has a shadow root, because server-side rendering can give it one
// through a `<template shadowrootmode>` element. in that case, the server-side
// preload embeds the stylesheet as a `<style data-core-css>` child instead. because
// of this, clearing every child of a server-rendered shadow root leaves each later
// client render unstyled. pierre rebuilds the <pre> element, but it never emits the
// core css again for a managed container. one sheet covers the unified, split, and
// wrap layouts, so the server-rendered sheet stays correct.
export const clearPierreRender = (host: HTMLElement): void => {
	for (const node of [...(host.shadowRoot?.children ?? [])])
		if (node instanceof HTMLPreElement) node.remove();
};

export const pierreFileOptions = (wrap: boolean): FileOptions<undefined> => ({
	...PIERRE_BASE_OPTIONS,
	disableFileHeader: true,
	overflow: wrap ? "wrap" : "scroll"
});

// a renderer with a missing language paints plain text first, and it shows
// the highlighted version only after the shared highlighter becomes ready.
// before that point, the first render waits on the shiki import and paints
// nothing, so this code warms the highlighter here
if (browser) void getSharedHighlighter({ themes: [PIERRE_THEME_NAME], langs: [] });
