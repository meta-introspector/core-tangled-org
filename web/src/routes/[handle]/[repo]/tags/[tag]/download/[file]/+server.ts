import { error, redirect } from "@sveltejs/kit";
import { listArtifacts } from "#lib/api/artifact.ts";
import { tag, tags, type GitTarget } from "#lib/api/gitclient.ts";
import { toHttpError } from "#lib/api/load.ts";
import type * as ListTags from "#lib/api/lexicons/types/org/tangled/temp/git/listTags.ts";
import { didOf } from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

const OID = /^[0-9a-f]{40}([0-9a-f]{24})?$/;

const resolveTag = async (git: GitTarget, param: string): Promise<ListTags.TagInfo | undefined> => {
	if (!OID.test(param)) return tag(git, param).catch(() => undefined);
	let cursor: string | undefined;
	do {
		const page = await tags(git, 100, cursor);
		const found = page.tags.find((candidate) => candidate.annotation?.oid === param);
		if (found) return found;
		cursor = page.cursor;
	} while (cursor);
};

// legacy download links: /tags/{tag}/download/{file}
export const GET: RequestHandler = async (event) => {
	const { ctx, git } = await resolveRepoFromParams(event);
	const info = await resolveTag(git, event.params.tag);
	if (!info) error(404, "Not found");

	const artifacts = await listArtifacts(ctx, didOf(git.repo), {
		signal: event.request.signal
	}).catch((cause) => toHttpError(cause, "Could not load artifacts"));
	const artifact = artifacts.find(
		(candidate) =>
			candidate.name === event.params.file &&
			(candidate.oid === info.oid || candidate.oid === info.annotation?.oid)
	);
	if (!artifact) error(404, "Not found");

	const { handle, repo } = event.params;
	redirect(
		302,
		`/${encodeURIComponent(handle)}/${encodeURIComponent(repo)}/artifacts/${rkeyFromUri(artifact.uri)}`
	);
};
