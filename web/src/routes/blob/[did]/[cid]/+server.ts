import { isCid, isDid, isHandle } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "#lib/api/client.ts";
import { INVALID_HANDLE, fetchMiniDoc } from "#lib/api/identity.ts";
import { isPublicManifest } from "#lib/api/public.ts";
import { getReposByRepoDids } from "#lib/api/records.ts";
import { camoUrl } from "#lib/server/camo.ts";
import { getConfig } from "#lib/server/config.ts";
import type { RequestHandler } from "./$types";

const MAX_AGE = 3600;

const missing = () =>
	new Response("Not found", { status: 404, headers: { "cache-control": "private, no-store" } });

// always redirect, never stream the bytes: an svg served from this origin
// would run its scripts as us when opened directly
export const GET: RequestHandler = async ({ params, fetch }) => {
	const { did, cid } = params;
	if (!isDid(did) || !isCid(cid)) return missing();

	const config = getConfig();
	const ctx = createBobbinClient({ serviceUrl: config.bobbinUrl, fetch });
	const repos = await getReposByRepoDids(ctx, [did]).catch(() => null);
	if (
		!Array.isArray(repos?.items) ||
		repos.items.some((repo) => !repo?.value || !isPublicManifest(repo.value))
	)
		return missing();

	const doc = await fetchMiniDoc(ctx, did).catch(() => null);
	if (!doc?.pds || doc.did !== did) return missing();
	// masked private repos come back empty like actors but have no handle
	if (!repos.items.length && (!isHandle(doc.handle) || doc.handle === INVALID_HANDLE))
		return missing();

	const target = new URL("/xrpc/com.atproto.sync.getBlob", doc.pds);
	target.searchParams.set("did", did);
	target.searchParams.set("cid", cid);

	// a pds the worker cannot be aimed at still serves the image itself, which
	// is what dev runs on
	const signed = camoUrl(target.href);
	if (!signed && config.camoSecret) return missing();
	const location = signed ?? target.href;
	return new Response(null, {
		status: 302,
		headers: { location, "cache-control": `public, max-age=${MAX_AGE}` }
	});
};
