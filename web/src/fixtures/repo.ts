import type { GitRepoInfo } from "#lib/components/repo/types.ts";

export const repo: GitRepoInfo = {
	uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
	rkey: "3jzrepo",
	name: "tangled",
	ownerDid: "did:plc:owner",
	ownerHandle: "alice.test",
	repoDid: "did:plc:repo",
	knot: "knot1.tangled.sh",
	private: false,
	git: { defaultBranch: "main", isEmpty: false }
};
