import { error, json } from "@sveltejs/kit";
import { CAPABILITY_TTL_MS, knotCapabilities } from "#lib/api/knot.ts";
import { knotOf, type KnotOrigin } from "#lib/api/syntax.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = async ({ params }) => {
	let knot: KnotOrigin;
	try {
		knot = knotOf(params.knot);
	} catch {
		error(400, "Not a knot origin");
	}
	const capabilities = await knotCapabilities(knot);
	if (capabilities === null) {
		return json(
			{ error: "KnotUnreachable" },
			{ status: 502, headers: { "cache-control": "no-store" } }
		);
	}
	return json(
		{ capabilities },
		{ headers: { "cache-control": `public, max-age=${CAPABILITY_TTL_MS / 1000}` } }
	);
};
