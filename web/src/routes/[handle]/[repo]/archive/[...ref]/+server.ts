import { error } from "@sveltejs/kit";
import {
	archiveUrl,
	defaultArchivePrefix,
	immutableArchiveUrl,
	parseArchiveRequest
} from "#lib/api/archive.ts";
import { commitAtRef } from "#lib/api/knotmirror.ts";
import { toHttpError } from "#lib/api/load.ts";
import { getConfig } from "#lib/server/config.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

// bobbin's url behind the redirect can move. the bytes there keep their year
const ADDRESSED_CACHE = "public, max-age=86400";

// resolving the ref here pins the redirect and the nix lock to one commit
export const GET: RequestHandler = async (event) => {
	const request = parseArchiveRequest(
		event.params.ref,
		event.url.searchParams,
		event.request.headers.get("user-agent") ?? ""
	);
	if (!request) error(404, "Not found");

	const { git, view } = await resolveRepoFromParams(event);
	const found = await commitAtRef(git.ctx, git.repo, request.ref, {
		signal: event.request.signal
	}).catch((cause) => toHttpError(cause, "Could not resolve ref"));
	if (!found) error(404, `${request.ref} does not exist`);

	const served = {
		ref: found.oid.toLowerCase(),
		format: request.format,
		prefix: request.prefix || defaultArchivePrefix(view.value.declaration.name, request.ref)
	};
	const addressed = request.ref === served.ref && request.prefix !== "" && !request.guessed;
	const headers = new Headers({
		location: archiveUrl(getConfig().bobbinUrl, { repo: git.repo, ...served }),
		link: `<${immutableArchiveUrl(event.url.origin, git.repo, served)}>; rel="immutable"`,
		"cache-control":
			view.value.visibility === "private"
				? "private, no-store"
				: addressed
					? ADDRESSED_CACHE
					: "no-cache"
	});
	if (request.guessed) headers.set("vary", "User-Agent");
	return new Response(null, { status: 302, headers });
};
