import type { RepoCounts, RepoInfo } from "#lib/components/repo/types.ts";

export const chromeRepo: RepoInfo = {
	uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
	rkey: "3jzrepo",
	name: "tangled",
	ownerDid: "did:plc:owner",
	ownerHandle: "alice.test",
	repoDid: "did:plc:repo",
	knot: "knot1.tangled.sh",
	description: "community maintained docker config for the knot server",
	topics: [],
	git: { defaultBranch: "main", isEmpty: false }
};

export const chromeCounts: RepoCounts = { stars: 128, issues: 7, pulls: 17, forks: 12 };
