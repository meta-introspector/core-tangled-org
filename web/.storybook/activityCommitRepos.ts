import type { ActivityCommitRepo, ActivityRepoRef } from "#lib/components/profile/types.ts";

const commitTargets: ActivityRepoRef[] = [
	{
		repoDid: "did:plc:core",
		ownerDid: "did:plc:tangled",
		ownerHandle: "tangled.org",
		name: "core"
	},
	{
		repoDid: "did:plc:knot",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.tngl.sh",
		name: "knot"
	},
	{
		repoDid: "did:plc:spindle",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.tngl.sh",
		name: "spindle"
	},
	{
		repoDid: "did:plc:bobbin",
		ownerDid: "did:plc:tangled",
		ownerHandle: "tangled.org",
		name: "bobbin"
	}
];

export const activityCommitRepos = (monthsAgo: number, total: number): ActivityCommitRepo[] => {
	const counts = [Math.round(total * 0.6), Math.round(total * 0.25), Math.round(total * 0.1)];
	counts.push(total - counts.reduce((sum, count) => sum + count, 0));
	return counts
		.map((commits, index) => ({
			repo: commitTargets[(index + monthsAgo) % commitTargets.length],
			commits,
			recent: []
		}))
		.filter((entry) => entry.commits > 0);
};
