import type { WebConfig } from "#lib/server/config.ts";
import { themeAttribute, themeFromCookies } from "#lib/theme.ts";

export type PageHosts = Pick<WebConfig, "avatarUrl" | "camoUrl">;

// fills the markers app.html leaves for what only the request or the deploy knows
export const stampPage = (html: string, request: Request, { avatarUrl, camoUrl }: PageHosts) => {
	// the markers are all in the head, so replacing there avoids copying the body each time
	const end = html.indexOf("</head>");
	const split = end === -1 ? html.length : end;
	const head = html
		.slice(0, split)
		.replace("%tangled.theme%", themeAttribute(themeFromCookies(request.headers.get("cookie"))))
		.replace("%tangled.avatar%", avatarUrl)
		.replace("%tangled.camo%", camoUrl);
	return head + html.slice(split);
};
