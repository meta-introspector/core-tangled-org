import { error } from "@sveltejs/kit";
import { listArtifacts } from "#lib/api/artifact.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { didOf } from "#lib/api/syntax.ts";
import { gitTarget, requireGit, tag, tags } from "#lib/api/gitclient.ts";
import { settle, stream, unlessSpaceUpdating } from "#lib/api/load.ts";
import { toTagSummary } from "#lib/api/repo.ts";
import type * as ListTags from "#lib/api/lexicons/types/org/tangled/temp/git/listTags.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo).then(requireGit);
	// the params arrive decoded, the wire names are raw
	const name = event.params.tag;
	const tagPromise = repoPromise.then(async (repo) => {
		const git = gitTarget(parent.publicConfig, repo, event.fetch);
		let entry: ListTags.TagInfo | undefined = await tag(git, name).catch(
			unlessSpaceUpdating(undefined)
		);
		if (!entry && name === "latest") {
			entry = await tags(git, 1)
				.then((results) => results.tags[0])
				.catch(unlessSpaceUpdating(undefined));
		}
		if (!entry) error(404, `no tag named ${name}`);
		return toTagSummary(entry);
	});
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const artifacts = Promise.all([repoPromise, tagPromise]).then(([repo, summary]) =>
		repo.repoDid
			? listArtifacts(ctx, didOf(repo.repoDid))
					.then((list) =>
						list.filter(
							(artifact) =>
								artifact.oid === summary.commitHash ||
								artifact.oid === summary.tagHash
						)
					)
					.catch(() => [])
			: []
	);
	return settle({ tag: stream(tagPromise), artifacts: stream(artifacts) });
};
