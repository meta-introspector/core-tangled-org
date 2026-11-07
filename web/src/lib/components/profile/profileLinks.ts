import { isDid } from "@atcute/lexicons/syntax";
import type { ExternalHref } from "#lib/safeHref.ts";

export type ProfileLinkTarget = { label: string } & (
	{ href: string; external: false } | { href: ExternalHref; external: true }
);

const ATPROTO_BROWSER = "https://pdsls.dev";

export const profileLinkTarget = (raw: string): ProfileLinkTarget | null => {
	const link = raw.trim();
	if (isDid(link)) return { href: `/${link}`, label: link, external: false };
	if (link.startsWith("at://")) {
		const [authority, ...rest] = link.slice("at://".length).split("/").filter(Boolean);
		if (!authority) return null;
		if (rest.length === 0) return { href: `/${authority}`, label: authority, external: false };
		return {
			href: `${ATPROTO_BROWSER}/${link}` as ExternalHref,
			label: link.slice("at://".length),
			external: true
		};
	}
	try {
		const url = new URL(link);
		if (url.protocol !== "http:" && url.protocol !== "https:") return null;
		return { href: url.toString() as ExternalHref, label: url.hostname, external: true };
	} catch {
		return null;
	}
};
