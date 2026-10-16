import { createBobbinClient } from "#lib/api/client.ts";
import { fetchStringContents, loadStringSubject } from "#lib/api/strings.ts";
import { getPublicConfig } from "#lib/server/config.ts";
import type { RequestHandler } from "./$types";

const inlineDisposition = (name: string): string => {
	// eslint-disable-next-line no-control-regex -- a control character is never a filename
	const safe = name.replace(/[\u0000-\u001f\u007f]/g, "_");
	const ascii = safe.replace(/[^\x20-\x7e]/g, "_").replace(/["\\]/g, "_");
	const encoded = encodeURIComponent(safe).replace(
		/['()*]/g,
		(char) => `%${char.charCodeAt(0).toString(16).toUpperCase()}`
	);
	return `inline; filename="${ascii}"; filename*=UTF-8''${encoded}`;
};

export const GET: RequestHandler = async ({ params, fetch, request }) => {
	const config = getPublicConfig();
	const ctx = createBobbinClient({ serviceUrl: config.bobbinUrl, fetch });
	const subject = await loadStringSubject(ctx, params.handle, params.rkey);
	const { record } = subject;

	const etag = `"${record.cid}"`;
	const headers = {
		"cache-control": "public, max-age=60",
		etag,
		"x-content-type-options": "nosniff"
	};

	const asked = (request.headers.get("if-none-match") ?? "").replace(/^W\//, "");
	if (asked === etag) return new Response(null, { status: 304, headers });

	return new Response(await fetchStringContents(fetch, subject), {
		headers: {
			...headers,
			"content-type": "text/plain; charset=utf-8",
			"content-disposition": inlineDisposition(record.value.snippet.name)
		}
	});
};
