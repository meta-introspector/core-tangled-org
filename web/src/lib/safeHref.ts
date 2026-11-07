// links taken from records (repo website, profile links, .gitmodules) are written by
// whoever owns them, and svelte puts any scheme into href. only the schemes a browser
// would run as code are dropped; everything else is returned exactly as written.
// parsed with URL rather than matched as text, because browsers strip tabs, newlines
// and leading spaces first, so "java\tscript:" still runs
const EXECUTABLE = new Set(["javascript:", "vbscript:", "data:"]);

export const safeHref = (raw: string | null | undefined): ExternalHref | undefined => {
	if (!raw) return undefined;
	try {
		const { protocol } = new URL(raw, "https://relative.invalid/");
		return EXECUTABLE.has(protocol) ? undefined : (raw as ExternalHref);
	} catch {
		// nothing that fails to parse can be a script url, so leave it as it was
		return raw as ExternalHref;
	}
};

declare const vetted: unique symbol;

// an off-site link: a literal url, or a record link that went through safeHref
export type ExternalHref =
	| `https://${string}`
	| `http://${string}`
	| `mailto:${string}`
	| (string & { readonly [vetted]: true });

// every link with a scheme leaves the app, so it opens in a new tab and hands over
// neither the opener nor the referrer; extra rel words (me, ugc, nofollow) are kept.
// mailto opens the mail client in place
export const externalLinkAttrs = (href: string | undefined, rel?: string | null) =>
	href && /^([a-z][a-z\d+.-]*:|\/\/)/i.test(href) && !/^mailto:/i.test(href)
		? {
				target: "_blank",
				rel: [...new Set(["noopener", "noreferrer", ...(rel ?? "").split(/\s+/)])]
					.filter(Boolean)
					.join(" ")
			}
		: {};
