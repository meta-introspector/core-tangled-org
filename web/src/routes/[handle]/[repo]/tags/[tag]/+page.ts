import { error } from "@sveltejs/kit";
import { gitTarget, requireGit, tag, tags } from "#lib/api/gitclient.ts";
import { settle, stream } from "#lib/api/load.ts";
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
		let entry: ListTags.TagInfo | undefined = await tag(git, name).catch(() => undefined);
		if (!entry && name === "latest") {
			entry = await tags(git, 1)
				.then((results) => results.tags[0])
				.catch(() => undefined);
		}
		if (!entry) error(404, `no tag named ${name}`);
		return toTagSummary(entry);
	});
	return settle({ tag: stream(tagPromise) });
};
