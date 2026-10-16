import type { Chunk } from "#lib/api/lexicons/types/org/tangled/temp/search/searchCode.ts";
import { languageForPath } from "#lib/components/repo/languageColors.ts";
import type { ThemedToken } from "#lib/components/search/chunks.ts";

const resolvedCache = new Map<string, string | null>();
const inflightLoads = new Map<string, Promise<void>>();

export const resolveLanguage = (lang?: string | null, path?: string): string | null => {
	const candidate = lang || (path ? languageForPath(path) : null);
	if (!candidate) return null;

	const key = candidate.toLowerCase();
	if (resolvedCache.has(key)) return resolvedCache.get(key)!;

	return key;
};

export const highlightChunks = async (
	chunks: Chunk[],
	lang: string
): Promise<ThemedToken[][][] | null> => {
	if (chunks.length === 0) return null;
	try {
		const { SYNTAX_THEME_NAME, getSharedHighlighter } = await import("#lib/syntax.ts");
		const hl = await getSharedHighlighter({ themes: [SYNTAX_THEME_NAME], langs: [] });

		let resolved = resolvedCache.get(lang);
		if (resolved === undefined) {
			const bundled = hl.getBundledLanguages();
			resolved =
				lang in bundled
					? lang
					: lang.toLowerCase() in bundled
						? lang.toLowerCase()
						: (hl.resolveLangAlias(lang) ??
							hl.resolveLangAlias(lang.toLowerCase()) ??
							null);
			if (resolved && !(resolved in bundled)) resolved = null;
			resolvedCache.set(lang, resolved);
		}

		if (!resolved) return null;

		if (!hl.getLoadedLanguages().includes(resolved)) {
			let loadPromise = inflightLoads.get(resolved);
			if (!loadPromise) {
				loadPromise = hl.loadLanguage(resolved).finally(() => {
					inflightLoads.delete(resolved!);
				});
				inflightLoads.set(resolved, loadPromise);
			}
			await loadPromise;
		}

		return chunks.map((chunk) => {
			const cleaned = chunk.content.replace(/\n$/, "");
			const res = hl.codeToTokens(cleaned, {
				lang: resolved!,
				theme: SYNTAX_THEME_NAME,
				defaultColor: false,
				cssVariablePrefix: "--diffs-token-"
			});
			return res.tokens as ThemedToken[][];
		});
	} catch {
		return null;
	}
};
