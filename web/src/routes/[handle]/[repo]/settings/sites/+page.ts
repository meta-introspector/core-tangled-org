import { requireRepoAdmin } from "#lib/api/access.ts";
import { branches, gitTarget } from "#lib/api/gitclient.ts";
import { settle, stream } from "#lib/api/load.ts";
import { branchSummaries } from "#lib/api/repo.ts";
import { REF_LIMIT } from "#lib/api/repoIndex.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	requireRepoAdmin(parent.access);

	// fall back to whatever the site already deploys if the knot cannot list branches
	const names = branches(
		gitTarget(parent.publicConfig, await parent.repo, event.fetch),
		REF_LIMIT
	)
		.then((res) => branchSummaries(res).map((b) => b.name))
		.catch((): string[] => []);

	return settle({ branches: stream(names) });
};
