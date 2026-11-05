import type { Did, Handle } from "@atcute/lexicons/syntax";
import type { ProfileRecord } from "#lib/api/records.ts";
import type {
	ActivityIssue,
	ActivityPull,
	ActivityRepo,
	ProfileActivityData,
	ProfileCounts,
	RepoCardData
} from "#lib/components/profile/types.ts";

export const identity = { did: "did:plc:david", handle: "david.tngl.sh" } satisfies {
	did: Did;
	handle: Handle;
};

export const profile = {
	$type: "org.tangled.actor.profile",
	description: "building distributed systems, rust backends, and strange social software.",
	pronouns: "she/her",
	location: "the internet",
	links: ["https://tangled.org"]
} as ProfileRecord;

export const organizationProfile = {
	...profile,
	isOrganization: true,
	pronouns: undefined,
	location: undefined
} as ProfileRecord;

export const counts: ProfileCounts = {
	repos: 30,
	stars: 42,
	strings: 18,
	followers: 523,
	following: 206,
	vouches: 12
};

export const repos: RepoCardData[] = Array.from({ length: 30 }, (_, index) => ({
	name: `repository-${index}`,
	repoDid: `did:plc:repo${index}`,
	ownerHandle: identity.handle,
	description: "A representative repository description that exercises normal wrapping.",
	createdAt: "2026-08-19T12:00:00Z",
	language: index % 2 === 0 ? "Rust" : "TypeScript",
	stars: 10 + index,
	forks: index % 5
}));

const activityShape = [
	{ commits: 268, repos: 1, issues: 3, pulls: 6 },
	{ commits: 431, repos: 0, issues: 5, pulls: 12 },
	{ commits: 152, repos: 2, issues: 1, pulls: 4 },
	{ commits: 604, repos: 0, issues: 7, pulls: 15 },
	{ commits: 312, repos: 1, issues: 2, pulls: 8 },
	{ commits: 1300, repos: 3, issues: 4, pulls: 10 }
];
export const activity: ProfileActivityData = {
	months: activityShape.map((month, index) => {
		const monthsAgo = 5 - index;
		return {
			monthsAgo,
			commits: month.commits,
			repos: Array.from({ length: month.repos }, (_, repo): ActivityRepo => ({
				repoDid: `did:plc:repo-${monthsAgo}-${repo}`,
				ownerHandle: identity.handle,
				name: `${["knot", "spindle", "bobbin"][repo % 3]}-${monthsAgo}${repo}`,
				forked: repo % 3 === 2
			})),
			issues: Array.from({ length: month.issues }, (_, issue): ActivityIssue => ({
				uri: `at://${identity.did}/sh.tangled.repo.issue/3mi${monthsAgo}${issue}`,
				rkey: `3mi${monthsAgo}${issue}`,
				title: "Knot mirror drops refs after a force push",
				state: issue % 3 === 0 ? ("closed" as const) : ("open" as const),
				repo: {
					repoDid: "did:plc:core",
					ownerHandle: "tangled.org",
					name: "core"
				}
			})),
			pulls: Array.from({ length: month.pulls }, (_, pull): ActivityPull => ({
				uri: `at://${identity.did}/sh.tangled.repo.pull/3mp${monthsAgo}${pull}`,
				rkey: `3mp${monthsAgo}${pull}`,
				title: "Derive activity geometry from the measured width",
				state: pull % 4 === 3 ? ("open" as const) : ("merged" as const),
				repo: {
					repoDid: "did:plc:core",
					ownerHandle: "tangled.org",
					name: "core"
				}
			}))
		};
	}),
	truncated: true
};
