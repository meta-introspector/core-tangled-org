import { isRecordKey, type Did } from "@atcute/lexicons/syntax";
import { error, json } from "@sveltejs/kit";
import { toHttpError } from "#lib/api/load.ts";
import { loadTicketRef } from "#lib/api/ticketRef.ts";
import { didFromUri } from "#lib/api/uri.ts";
import { resolveRepoViewFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = async (event) => {
	const { rkey } = event.params;
	if (!isRecordKey(rkey)) error(404, "Ticket not found");
	const { ctx, view, config } = await resolveRepoViewFromParams(event);
	const ref = await loadTicketRef(
		ctx,
		didFromUri(view.uri) as Did,
		rkey,
		config,
		event.fetch
	).catch((cause) => toHttpError(cause, "Could not load ticket"));
	return json(ref, { headers: { "cache-control": "private, max-age=30" } });
};
