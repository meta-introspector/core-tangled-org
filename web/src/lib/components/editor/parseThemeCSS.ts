import { parse } from "@eslint/css-tree";
import { MAX_THEME_BYTES } from "#lib/customTheme.ts";

export function parseThemeCSS(css: string) {
	if (css.length > MAX_THEME_BYTES) return null;
	let depth = 0;
	try {
		return parse(css, {
			positions: true,
			parseCustomProperty: true,
			onToken(type, _start, _end, index) {
				if (this.isBlockOpenerTokenType(type)) {
					if (++depth > 128) throw new RangeError("CSS nesting limit");
				} else if (
					this.isBlockCloserTokenType(type) &&
					this.getBlockTokenPairIndex(index) >= 0
				)
					depth--;
			}
		});
	} catch {
		return null;
	}
}
