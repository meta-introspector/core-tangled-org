import { runInNewContext } from "node:vm";
import { describe, expect, it } from "vitest";
import { hasThemeImport, MAX_THEME_BYTES, validateCSS } from "#lib/customTheme.ts";
import { stampPage } from "#lib/server/page.ts";

describe("theme stylesheets", () => {
	it.each([
		`:root { --paper: #faf6ef; } .dark { --paper: #17251e }`,
		`/* load no url(foo) */ main > pre { font: italic 1em monospace; tab-size: 2 }`,
		`@keyframes drift { to { transform: translateX(2px) } }`,
		`@media (width > 40rem) { article { scroll-behavior: smooth } }`,
		String.raw`.t\:large { animation: drift 2s ease-out }`,
		`@font-face { font-family: Test; src: local("Arial") }`
	])("preserves ordinary CSS verbatim", (css) => {
		expect(validateCSS(css)).toBe(css);
		expect(validateCSS(css, true)).toBe(css);
	});

	it.each([
		`@import "other.css";`,
		String.raw`@\import "other.css";`,
		`@im/**/port "other.css";`,
		"URL(foo)",
		String.raw`u\000072 l(foo)`,
		"image-set('one.png' 1x)",
		"-webkit-image-set('one.png' 1x)",
		"image('one.png')",
		"-moz-image-rect('one.png', 0, 1, 1, 0)",
		"src('font.woff')",
		"expression(0)",
		"behavior: something",
		String.raw`-moz-\62 inding: something`,
		"</StYle",
		"/* </style */",
		"<\\/style",
		`p::before {content:'/*'} p {background: url(image)} /* */`,
		`p::before {content:'\r} p::after {content:'/*'} p {background: url(image)} /* */`,
		`p { background: red/**/url(image) }`
	])("rejects blocked syntax: %s", (css) => {
		expect(() => validateCSS(css)).toThrow();
		expect(() => validateCSS(css, true)).toThrow();
	});

	it.each([
		`@import "https://fonts.example/theme.css";`,
		`@IMPORT url( 'https://fonts.example/theme.css' ) layer(base) screen;`,
		`@font-face { src: URL(https://fonts.example/regular.woff2) format('woff2') }`,
		`body { background: url("https://images.example/a(1).png?v=2#paper") }`
	])("allows literal HTTPS references only with permission: %s", (css) => {
		expect(() => validateCSS(css)).toThrow("Allow external resources");
		expect(validateCSS(css, true)).toBe(css);
	});

	it.each([
		`@import url(//fonts.example/theme.css);`,
		`@import "http://fonts.example/theme.css";`,
		`@import var(--theme);`,
		`url(data:image/png;base64,AAAA)`,
		`url(#fragment)`,
		`url("/assets/paper.png")`,
		`url("https://")`,
		`url("https://bad host/image")`,
		`url("https://images.example/image" other)`,
		`image-set(url(https://images.example/one.png) 1x)`,
		`@import "https://fonts.example/theme.css"; p { background: url(local.png) }`
	])("keeps unsupported references blocked after consent: %s", (css) => {
		expect(() => validateCSS(css, true)).toThrow();
	});

	it("detects imports without treating comments as imports", () => {
		expect(hasThemeImport(`/* @import */ :root { color: red }`)).toBe(false);
		expect(hasThemeImport(`url(https://images.example/@import.png)`)).toBe(false);
		expect(hasThemeImport(`@IMPORT url(https://fonts.example/theme.css);`)).toBe(true);
	});

	it("limits UTF-8 bytes before compiling or storing", () => {
		const css = "é".repeat(MAX_THEME_BYTES / 2);
		expect(validateCSS(css)).toBe(css);
		expect(() => validateCSS(css + " ")).toThrow("32 KiB");
	});
});

function firstPaint(
	value: string | null,
	path = "/",
	storageKey = "tangled.theme.css",
	storageBlocked = false
) {
	const url = new URL(path, "https://tangled.org");
	const html = stampPage(
		'<html %tangled.theme%><head><script id="restore-custom-theme"></script></head></html>',
		new Request(url),
		{ avatarUrl: "", camoUrl: "" }
	);
	const script = html.match(/<script>([\s\S]*?)<\/script>/)?.[1];
	if (!script) throw new Error("missing theme bootstrap");
	class Sheet {
		css = "";
		replaceSync(css: string) {
			this.css = css;
		}
	}
	const sheets: Sheet[] = [];
	let style = "";
	runInNewContext(script, {
		URL,
		TextEncoder,
		location: url,
		localStorage: {
			getItem(key: string) {
				if (storageBlocked) throw new Error("disabled");
				return key === storageKey ? value : null;
			}
		},
		CSSStyleSheet: Sheet,
		document: {
			documentElement: { getAttribute: () => null },
			adoptedStyleSheets: sheets,
			createElement: () => ({ textContent: "" }),
			head: { append: (node: { textContent: string }) => (style = node.textContent) }
		}
	});
	return sheets[0]?.css ?? style;
}

describe("installed stylesheet", () => {
	it("restores CSS larger than a cookie synchronously", () => {
		const css = "/*" + "-".repeat(8192) + "*/body { color: green }";
		expect(firstPaint(css)).toBe(css);
	});
	it.each(["/repo?other=1&notheme=1", "/settings/appearance?notheme=1"])(
		"leaves recovery pages untouched: %s",
		(path) => {
			expect(firstPaint("body {display: none}", path)).toBe("");
		}
	);
	it.each(["/settings/appearance", "/settings/appearance/?string=demo"])(
		"themes the editor before hydration: %s",
		(path) => {
			const css = ":root { --color-background-canvas: plum; }";
			expect(firstPaint(css, path)).toBe(css);
		}
	);
	it("restores imports only from an approved installed record", () => {
		const css = '@import "https://example.com/theme.css";';
		const granted = JSON.stringify({ css, allowExternal: true });
		const key = "tangled.theme.installed";
		expect(firstPaint(granted, "/", key)).toBe(css);
		expect(firstPaint(granted, "/?notheme=1", key)).toBe("");
		expect(firstPaint(granted)).toBe("");
		for (const allowExternal of [false, "true", null]) {
			expect(firstPaint(JSON.stringify({ css, allowExternal }), "/", key)).toBe("");
		}
	});
	it("skips disabled CSS before hydration", () => {
		const css = "body { color: green }";
		const disabled = JSON.stringify({ css, allowExternal: false, disabled: true });
		expect(firstPaint(disabled, "/", "tangled.theme.installed")).toBe("");
	});
	it("ignores unavailable storage or invalid CSS", () => {
		expect(firstPaint(null)).toBe("");
		expect(firstPaint("body {display:none}", "/", undefined, true)).toBe("");
		expect(firstPaint("@import 'old.css'")).toBe("");
	});
});
