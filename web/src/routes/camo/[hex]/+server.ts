import { error } from "@sveltejs/kit";
import { camoUrl } from "#lib/server/camo.ts";
import { signableTarget } from "#lib/server/camotarget.ts";
import type { RequestHandler } from "./$types";

// the signed url only changes when the secret does, so it can cache for a day
const MAX_AGE = 86400;

const HEX = /^(?:[0-9a-f]{2})+$/;

export const GET: RequestHandler = ({ params }) => {
	const hex = params.hex.toLowerCase();
	if (!HEX.test(hex)) error(400, "Not a camo url");

	const target = Buffer.from(hex, "hex").toString("utf8");
	let parsed: URL;
	try {
		parsed = new URL(target);
	} catch {
		error(400, "Not a camo url");
	}
	if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
		error(400, "Not a camo url");
	}
	// the signer is publicly reachable, so it must not aim the worker at internal hosts
	if (!signableTarget(parsed)) error(400, "Not a camo url");

	// redirecting unsigned would make this an open redirect, so no secret means
	// no images at all
	const signed = camoUrl(target);
	if (!signed) error(404, "Camo is not configured");

	return new Response(null, {
		status: 302,
		headers: {
			location: signed,
			"cache-control": `public, max-age=${MAX_AGE}`
		}
	});
};
