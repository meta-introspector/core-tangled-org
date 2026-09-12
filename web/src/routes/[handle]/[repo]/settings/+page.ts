import { createBobbinClient } from "$lib/api/client";
import { branches, gitTarget } from "$lib/api/gitclient";
import { DEFAULT_LABEL_OWNER, listLabelDefinitions, type LabelView } from "$lib/api/labels";
import { settle, stream } from "$lib/api/load";
import { sortBranches, toBranchSummary } from "$lib/api/repo";
import { REF_LIMIT } from "$lib/api/repoIndex";
import type { PageLoad } from "./$types";

export interface RepoLabels {
	defaults: LabelView[];
	custom: LabelView[];
}

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const repo = parent.repo;

	const branchNames = branches(gitTarget(parent.publicConfig, repo, event.fetch), REF_LIMIT)
		.then((res) => sortBranches((res.branches ?? []).map(toBranchSummary)).map((b) => b.name))
		.catch(() => []);

	const labels = Promise.all([
		listLabelDefinitions(ctx, DEFAULT_LABEL_OWNER),
		repo.ownerDid === DEFAULT_LABEL_OWNER
			? Promise.resolve([])
			: listLabelDefinitions(ctx, repo.ownerDid)
	])
		.then(([defaults, custom]): RepoLabels => ({ defaults, custom }))
		.catch((): RepoLabels => ({ defaults: [], custom: [] }));

	return settle({ branches: stream(branchNames), labels: stream(labels) });
};
