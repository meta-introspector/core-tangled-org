import type { Action } from "svelte/action";
import { PIERRE_THEME_NAME } from "$lib/components/repo/pierre";

const BLOCK = /<pre><code class="language-([^"]+)">([\s\S]*?)<\/code><\/pre>/g;

const MAX_SSR_BLOCK_CHARS = 50_000;

const MAX_CSR_BLOCK_CHARS = 200_000;

const ENTITIES: Record<string, string> = {
	amp: "&",
	lt: "<",
	gt: ">",
	quot: '"',
	"#39": "'",
	"#x27": "'",
	"#x2F": "/"
};

const decodeEntities = (value: string): string =>
	value.replace(/&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z#0-9]+);/g, (match, body: string) => {
		if (body.startsWith("#x") || body.startsWith("#X"))
			try {
				return String.fromCodePoint(parseInt(body.slice(2), 16));
			} catch {
				return match;
			}
		if (body.startsWith("#")) {
			const point = parseInt(body.slice(1), 10);
			return Number.isNaN(point) ? match : String.fromCodePoint(point);
		}
		return ENTITIES[body] ?? match;
	});

const INNER = /<code[^>]*>([\s\S]*)<\/code>\s*<\/pre>/;

type Highlighter = Awaited<ReturnType<typeof import("@pierre/diffs").getSharedHighlighter>>;

const loadHighlighter = async (langs: string[]): Promise<Highlighter | null> => {
	try {
		const { getSharedHighlighter } = await import("@pierre/diffs");
		return await getSharedHighlighter({ themes: [PIERRE_THEME_NAME], langs });
	} catch {
		return null;
	}
};

const highlightInner = (highlighter: Highlighter, code: string, lang: string): string | null => {
	let full: string;
	try {
		full = highlighter.codeToHtml(code, {
			lang,
			theme: PIERRE_THEME_NAME,
			defaultColor: false,
			cssVariablePrefix: "--diffs-token-"
		});
	} catch {
		return null;
	}
	return INNER.exec(full)?.[1] ?? null;
};

export const highlightCodeblocks = async (html: string): Promise<string> => {
	const found = [...html.matchAll(BLOCK)];
	if (found.length === 0) return html;

	const blocks = found.flatMap((match) => {
		const [raw, lang, escaped] = match as unknown as [string, string, string];
		const code = decodeEntities(escaped);
		return code.length > 0 && code.length <= MAX_SSR_BLOCK_CHARS ? [{ raw, lang, code }] : [];
	});
	if (blocks.length === 0) return html;

	const highlighter = await loadHighlighter([...new Set(blocks.map((block) => block.lang))]);
	if (!highlighter) return html;

	const swapped = new Map<string, string>();
	for (const block of blocks) {
		if (swapped.has(block.raw)) continue;
		const inner = highlightInner(highlighter, block.code, block.lang);
		if (inner !== null)
			swapped.set(
				block.raw,
				`<pre><code class="language-${block.lang}">${inner}</code></pre>`
			);
	}
	if (swapped.size === 0) return html;
	return html.replace(BLOCK, (raw) => swapped.get(raw) ?? raw);
};

const LANG = /(?:^|\s)language-([^\s]+)/;

const idle = (): Promise<void> =>
	new Promise((resolve) => {
		const ric = (
			globalThis as {
				requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => void;
			}
		).requestIdleCallback;
		if (typeof ric === "function") ric(() => resolve(), { timeout: 1500 });
		else setTimeout(resolve, 0);
	});

export const enhanceCodeblocks: Action<HTMLElement, unknown> = (node) => {
	let cancelled = false;

	const run = async (): Promise<void> => {
		const plain = (el: Element): { code: HTMLElement; text: string } | null => {
			const code = el.firstElementChild;
			if (!(code instanceof HTMLElement) || code.querySelector("span") !== null) return null;
			const text = code.textContent ?? "";
			return text.length > 0 && text.length <= MAX_CSR_BLOCK_CHARS ? { code, text } : null;
		};
		const targets = [...node.querySelectorAll("pre")].flatMap((pre) => {
			const found = plain(pre);
			if (!found) return [];
			const lang = LANG.exec(found.code.className)?.[1];
			return lang ? [{ ...found, lang }] : [];
		});
		if (targets.length === 0) return;

		await idle();
		if (cancelled || !node.isConnected) return;
		const highlighter = await loadHighlighter([
			...new Set(targets.map((target) => target.lang))
		]);
		if (!highlighter || cancelled) return;

		for (const target of targets) {
			if (cancelled || !target.code.isConnected) continue;
			// a re-render may have highlighted it since
			if (target.code.querySelector("span") !== null) continue;
			const inner = highlightInner(highlighter, target.text, target.lang);
			if (inner !== null) target.code.innerHTML = inner;
		}
	};

	void run();
	return {
		update: () => void run(),
		destroy: () => {
			cancelled = true;
		}
	};
};
