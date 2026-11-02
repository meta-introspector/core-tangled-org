import type { RepoInfo } from "#lib/components/repo/types.ts";

export const repo: RepoInfo = {
	uri: "at://did:plc:alice/sh.tangled.repo/meow",
	rkey: "meow",
	name: "meow",
	ownerDid: "did:plc:alice",
	ownerHandle: "alice.tngl.sh",
	repoDid: "did:plc:meow",
	knot: "knot1.tangled.sh",
	description: "a small repository",
	git: { defaultBranch: "main", isEmpty: false }
};
