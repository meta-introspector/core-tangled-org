import type { ActivityRepoRef } from "#lib/components/profile/types.ts";

interface RepoGroup<T> {
	repo: ActivityRepoRef;
	items: T[];
}

export const repoPath = (repo: ActivityRepoRef) => `/${repo.ownerHandle}/${repo.name}`;

export const repoKey = (repo: ActivityRepoRef) => repo.repoDid || repoPath(repo);

export const groupByRepo = <T extends { repo: ActivityRepoRef }>(items: T[]): RepoGroup<T>[] => {
	const groups = new Map<string, RepoGroup<T>>();
	for (const item of items) {
		const key = repoKey(item.repo);
		const group = groups.get(key) ?? { repo: item.repo, items: [] };
		group.items.push(item);
		groups.set(key, group);
	}
	return [...groups.values()].sort((a, b) => b.items.length - a.items.length);
};
