import { createBobbinClient } from "$lib/api/client";
import { branches, gitTarget, hasGit } from "$lib/api/gitclient";
import { listLabelDefinitions } from "$lib/api/labels";
import { settle, stream } from "$lib/api/load";
import { branchSummaries } from "$lib/api/repo";
import { REF_LIMIT } from "$lib/api/repoIndex";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const repo = parent.repo;

	const branchNames = hasGit(repo)
		? branches(gitTarget(parent.publicConfig, repo, event.fetch), REF_LIMIT)
				.then((res) => branchSummaries(res).map((b) => b.name))
				.catch(() => [])
		: Promise.resolve([]);

	const labels = repo.repoDid
		? listLabelDefinitions(ctx, repo.repoDid).catch(() => [])
		: Promise.resolve([]);

	return settle({ branches: stream(branchNames), labels: stream(labels) });
};
