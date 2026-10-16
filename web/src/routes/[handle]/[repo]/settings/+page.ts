import { createBobbinClient } from "#lib/api/client.ts";
import { branches, gitTarget, hasGit } from "#lib/api/gitclient.ts";
import { listLabelDefinitions } from "#lib/api/labels.ts";
import { settle, stream } from "#lib/api/load.ts";
import { branchSummaries } from "#lib/api/repo.ts";
import { REF_LIMIT } from "#lib/api/repoIndex.ts";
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
