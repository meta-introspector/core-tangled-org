import { error } from "@sveltejs/kit";
import { artifactBlobUrl, listArtifacts } from "#lib/api/artifact.ts";
import { toHttpError } from "#lib/api/load.ts";
import { knotFor } from "#lib/api/repo.ts";
import { didOf } from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { fetchPublic } from "#lib/publicFetch.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

const HEADERS_TIMEOUT_MS = 30_000;

const refusesRepo = async (upstream: Response): Promise<boolean> =>
	upstream.status === 400 && (await upstream.json().catch(() => null))?.error === "RepoNotFound";

export const GET: RequestHandler = async (event) => {
	const { ctx, git, view } = await resolveRepoFromParams(event);
	if (view.value.visibility === "private" || !view.knot) error(404, "Not found");

	const artifacts = await listArtifacts(ctx, didOf(git.repo), {
		signal: event.request.signal
	}).catch((cause) => toHttpError(cause, "Could not load artifacts"));
	const artifact = artifacts.find(
		(candidate) => rkeyFromUri(candidate.uri) === event.params.rkey
	);
	if (!artifact) error(404, "Not found");

	const url = artifactBlobUrl(knotFor(view.knot), didOf(git.repo), artifact.blobCid);

	const headersDeadline = AbortSignal.timeout(HEADERS_TIMEOUT_MS);
	const abort = new AbortController();
	const onDeadline = () => abort.abort(headersDeadline.reason);
	headersDeadline.addEventListener("abort", onDeadline, { once: true });
	event.request.signal.addEventListener("abort", () => abort.abort(), { once: true });

	const upstream = await fetchPublic(event.fetch, url, { signal: abort.signal })
		.catch(() => error(502, "Artifact unavailable"))
		.finally(() => headersDeadline.removeEventListener("abort", onDeadline));
	if (upstream.status === 404 || (await refusesRepo(upstream))) error(404, "Not found");
	if (!upstream.ok || !upstream.body) error(502, "Artifact unavailable");

	const length = upstream.headers.get("content-length");
	return new Response(upstream.body, {
		headers: {
			"content-type": "application/octet-stream",
			"content-disposition": `attachment; filename*=UTF-8''${encodeURIComponent(artifact.name)}`,
			"x-content-type-options": "nosniff",
			"content-security-policy": "sandbox",
			"cache-control": "public, max-age=300",
			...(length ? { "content-length": length } : {})
		}
	});
};
