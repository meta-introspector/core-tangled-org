import { error } from "@sveltejs/kit";
import { isCid, isDid } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "#lib/api/client.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import { camoUrl } from "#lib/server/camo.ts";
import { getConfig } from "#lib/server/config.ts";
import type { RequestHandler } from "./$types";

// markup renders blob+at://<did>/<cid> against this route because resolving the
// did to a pds needs the network and the renderer is synchronous. the blob is
// content addressed, so only the pds mapping can go stale
const MAX_AGE = 3600;

export const GET: RequestHandler = async ({ params, fetch }) => {
	const { did, cid } = params;
	if (!isDid(did) || !isCid(cid)) error(404, "Not found");

	const config = getConfig();
	const ctx = createBobbinClient({ serviceUrl: config.bobbinUrl, fetch });
	const doc = await resolveMiniDoc(ctx, did).catch(() => null);
	if (!doc?.pds) error(404, "Not found");

	const target = new URL("/xrpc/com.atproto.sync.getBlob", doc.pds);
	target.searchParams.set("did", did);
	target.searchParams.set("cid", cid);

	// a pds the worker cannot be aimed at still serves the image itself, which
	// is what dev runs on
	const signed = camoUrl(target.href);
	if (!signed && config.camoSecret) error(404, "Not found");
	const location = signed ?? target.href;
	return new Response(null, {
		status: 302,
		headers: { location, "cache-control": `public, max-age=${MAX_AGE}` }
	});
};
