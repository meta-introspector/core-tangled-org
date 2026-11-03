import { isRecordKey } from "@atcute/lexicons/syntax";
import { error } from "@sveltejs/kit";
import { formatPatch } from "#lib/api/knotmirror.ts";
import { toHttpError } from "#lib/api/load.ts";
import { isRedirect, parseDiffRoute } from "#lib/api/pullRoute.ts";
import { listPatches } from "#lib/api/records.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = async (event) => {
	const { rkey, version: versionParam } = event.params;
	if (!isRecordKey(rkey)) error(404, "Not found");

	const { ctx, git } = await resolveRepoFromParams(event);
	const uri = `at://${git.repo}/org.tangled.track.ticket/${rkey}`;
	const patches = await listPatches(ctx, uri, { signal: event.request.signal }).catch((cause) =>
		toHttpError(cause, "Could not load pull request")
	);
	const versions = patches.items.map(({ value }) => ({
		base: value.base.oid,
		head: value.head.oid
	}));

	const route = parseDiffRoute(versions, versionParam);
	const version = isRedirect(route) ? undefined : versions[route.version];
	if (!version) error(404, "Not found");

	const body = await formatPatch(
		git.ctx,
		{ repo: git.repo, from: version.base, to: version.head },
		{ signal: event.request.signal }
	)
		.then((response) => response.text())
		.catch((cause) => toHttpError(cause, "Could not load patch"));

	return new Response(body, {
		headers: {
			"content-type": "text/plain; charset=utf-8",
			"content-disposition": `inline; filename="${rkey}-${versionParam}.patch"`
		}
	});
};
