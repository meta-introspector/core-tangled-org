import type {
	ActivityIssue,
	ActivityPull,
	ActivityRepo,
	ProfileActivityData,
	RepoCardData
} from "#lib/components/profile/types.ts";

export const pinned: RepoCardData[] = Array.from({ length: 6 }, (_, index) => ({
	name: `pinned-${index}`,
	repoDid: `did:plc:repo${index}`,
	ownerHandle: "alice.tngl.sh",
	description: "A representative pinned repository description.",
	createdAt: "2026-08-19T12:00:00Z",
	language: index % 2 === 0 ? "Rust" : "TypeScript",
	stars: 10 + index
}));

const repoRefs = (monthsAgo: number, count: number): ActivityRepo[] =>
	Array.from({ length: count }, (_, index) => ({
		repoDid: `did:plc:repo-${monthsAgo}-${index}`,
		ownerHandle: "alice.tngl.sh",
		name: `${["knot", "spindle", "bobbin", "loom"][index % 4]}-${monthsAgo}${index}`,
		forked: index % 3 === 2
	}));
const issueRefs = (monthsAgo: number, count: number): ActivityIssue[] =>
	Array.from({ length: count }, (_, index) => ({
		uri: `at://did:plc:alice/sh.tangled.repo.issue/3mi${monthsAgo}${index}`,
		rkey: `3mi${monthsAgo}${index}`,
		title: [
			"Pipeline logs truncate on reconnect",
			"Knot mirror drops refs after force push",
			"Profile activity chart overflows on mobile",
			"Spindle workflow cache is never evicted",
			"OAuth session refresh races on slow networks"
		][index % 5],
		state: index % 3 === 0 ? ("closed" as const) : ("open" as const),
		repo: {
			repoDid: "did:plc:core",
			ownerHandle: "tangled.org",
			name: "core"
		}
	}));
const pullRefs = (monthsAgo: number, count: number): ActivityPull[] =>
	Array.from({ length: count }, (_, index) => ({
		uri: `at://did:plc:alice/sh.tangled.repo.pull/3mp${monthsAgo}${index}`,
		rkey: `3mp${monthsAgo}${index}`,
		title: [
			"Share form primitives across creation flows",
			"Add org profile page",
			"Normalize organization tabs in the shared layout",
			"Derive activity geometry from measured width",
			"Reuse pinned repository grid across profiles"
		][index % 5],
		state: index % 4 === 3 ? ("open" as const) : ("merged" as const),
		repo: {
			repoDid: "did:plc:core",
			ownerHandle: "tangled.org",
			name: "core"
		}
	}));
const activityShape = [
	{ commits: 341, repos: 2, issues: 4, pulls: 9 },
	{ commits: 187, repos: 0, issues: 2, pulls: 5 },
	{ commits: 412, repos: 1, issues: 6, pulls: 11 },
	{ commits: 96, repos: 0, issues: 1, pulls: 3 },
	{ commits: 268, repos: 3, issues: 5, pulls: 7 },
	{ commits: 523, repos: 1, issues: 3, pulls: 14 }
];
export const activity: ProfileActivityData = {
	months: activityShape.map((month, index) => {
		const monthsAgo = 5 - index;
		return {
			monthsAgo,
			commits: month.commits,
			repos: repoRefs(monthsAgo, month.repos),
			issues: issueRefs(monthsAgo, month.issues),
			pulls: pullRefs(monthsAgo, month.pulls)
		};
	}),
	truncated: false
};
