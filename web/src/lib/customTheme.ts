export const MAX_THEME_BYTES = 32 * 1024;

const references = [
	/@import[ \n\t]*(["'])([^"'\\\s<>]+)\1/iy,
	/(?:@import[ \n\t]*)?url\([ \n\t]*(?:(["'])([^"'\\\s<>]+)\1|([^()"'\\\s<>]+))[ \n\t]*\)/iy
];
const invalidAddress = "Use a full https:// address in @import or url().";

function resourceEnd(css: string, offset: number) {
	for (const reference of references) {
		reference.lastIndex = offset;
		const match = reference.exec(css);
		if (!match) continue;
		const url = match[2] ?? match[3];
		if (!/^https:\/\/[^/?#]/i.test(url) || url.includes("/*") || !URL.canParse(url)) {
			throw new Error(invalidAddress);
		}
		return reference.lastIndex;
	}
	return offset;
}

// an unescaped newline ends a css string, even if the closing quote is missing
function policyText(css: string, allowExternal = false) {
	const source = css.replace(/\r\n?|\f/g, "\n");
	const escape = /\\(?:([\da-f]{1,6})[ \t\n]?|\n|([^]))/iy;
	let hasImport = false;
	let quote = "";
	let text = "";
	for (let i = 0; i < source.length; i++) {
		const ch = source[i];
		if (allowExternal && !quote && (ch === "@" || ch === "U" || ch === "u")) {
			const end = resourceEnd(source, i);
			if (end !== i) {
				if (ch === "@") hasImport = true;
				text += " ";
				i = end - 1;
				continue;
			}
		}
		if (ch === "\\") {
			escape.lastIndex = i;
			const match = escape.exec(source);
			if (!match) break;
			i = escape.lastIndex - 1;
			const cp = parseInt(match[1], 16);
			text += match[1]
				? String.fromCodePoint(cp > 0 && cp <= 0x10ffff ? cp : 0xfffd)
				: (match[2] ?? "");
		} else if (!quote && ch === "/" && source[i + 1] === "*") {
			const end = source.indexOf("*/", i + 2);
			if (end < 0) break;
			i = end + 1;
		} else {
			text += ch;
			if (quote && (quote === ch || ch === "\n")) quote = "";
			else if (!quote && (ch === '"' || ch === "'")) quote = ch;
		}
	}
	return { text, hasImport };
}

export function hasThemeImport(css: string): boolean {
	return policyText(css, true).hasImport;
}

export function validateCSS(css: string, allowExternal = false): string {
	if (css.length > MAX_THEME_BYTES || new TextEncoder().encode(css).length > MAX_THEME_BYTES) {
		throw new Error("Theme CSS must fit in 32 KiB.");
	}
	const { text } = policyText(css, allowExternal);
	if (/<\/style/i.test(css) || /<\/style/i.test(text))
		throw new Error("Theme CSS cannot close a style element.");
	if (/@import|url\s*\(/i.test(text)) {
		throw new Error(
			allowExternal
				? invalidAddress
				: 'Turn on "Allow external resources" to use @import or url().'
		);
	}
	if (
		/(?:src|image-set|image|-moz-image-rect|expression)\s*\(|(?:^|[^\w-])(?:behavior|-moz-binding)\s*:/i.test(
			text
		)
	) {
		throw new Error("Themes cannot use other resource functions or run expressions.");
	}
	return css;
}
