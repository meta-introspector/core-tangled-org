import { gitTarget, languages, requireGit } from "#lib/api/gitclient.ts";
import { settle, stream } from "#lib/api/load.ts";
import { toLanguageSlices } from "#lib/api/repoIndex.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const slices = Promise.resolve(parent.repo).then(async (repo) => {
		const target = requireGit(repo);
		if (target.git.languages) return toLanguageSlices(target.git.languages);
		const git = gitTarget(parent.publicConfig, target, event.fetch);
		const result = await languages(git, target.git.defaultBranch);
		return toLanguageSlices(result.languages ?? []);
	});
	return settle({ languages: stream(slices) });
};
