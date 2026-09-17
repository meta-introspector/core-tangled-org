import type { PersonData, RepoCardData } from "$lib/components/profile/types";

export const organizationLanguages = ["Go", "Rust", "JavaScript"];

export const organizationTopics = ["climate-change", "biology", "astronomy", "design"];

export const organizationManager = {
	did: "did:plc:organization-manager",
	handle: "user.tld"
};

export const organizationMembers: PersonData[] = Array.from({ length: 9 }, (_, index) => ({
	did: `did:plc:organization-member-${index + 1}`,
	handle: index === 0 ? "user.tld" : `member-${index + 1}.tld`,
	description: "Organization member",
	followers: 0,
	following: 0,
	viewerFollowRkey: null,
	isSelf: false
}));

export const organizationMemberCount = 86;

export const organizationRepoStats = {
	issues: 94,
	pulls: 76
};

export const viewerIsOrganizationOwner = true;

export const organizationOnboardingComplete = false;

export interface OrganizationSummary {
	did: string;
	handle: string;
	description?: string;
	members: number;
	repos: number;
	role: "owner" | "member";
}

export const userOrganizations: OrganizationSummary[] = [
	{
		did: "did:plc:organization-tangled",
		handle: "tangled.org",
		description: "Building a social coding platform on atproto.",
		members: 86,
		repos: 24,
		role: "owner"
	},
	{
		did: "did:plc:organization-microcosm",
		handle: "microcosm.blue",
		description: "Infrastructure and tooling for the atmosphere.",
		members: 12,
		repos: 9,
		role: "owner"
	},
	{
		did: "did:plc:organization-oceanography",
		handle: "oceanography.tld",
		description: "Open datasets and models for ocean research.",
		members: 41,
		repos: 17,
		role: "member"
	},
	{
		did: "did:plc:organization-fieldnotes",
		handle: "fieldnotes.tld",
		members: 4,
		repos: 2,
		role: "member"
	}
];

export interface MemberCandidate {
	did: string;
	handle: string;
	reason: "vouched" | "interacted";
}

export const memberCandidates: MemberCandidate[] = [
	{ did: "did:plc:candidate-1", handle: "oppi.tld", reason: "vouched" },
	{ did: "did:plc:candidate-2", handle: "icyphox.sh", reason: "vouched" },
	{ did: "did:plc:candidate-3", handle: "akshay.tld", reason: "interacted" },
	{ did: "did:plc:candidate-4", handle: "natalie.tld", reason: "interacted" },
	{ did: "did:plc:candidate-5", handle: "jules.tld", reason: "interacted" },
	{ did: "did:plc:candidate-6", handle: "rafael.tld", reason: "interacted" },
	{ did: "did:plc:candidate-7", handle: "sasha.tld", reason: "interacted" },
	{ did: "did:plc:candidate-8", handle: "wren.tld", reason: "interacted" }
];

export const organizationRepoSuggestions: RepoCardData[] = [
	{
		name: "core",
		repoDid: "did:plc:organization-repo-core",
		ownerHandle: "user.tld",
		description: "The main monorepo.",
		createdAt: "2024-11-04T09:12:00.000Z",
		language: "Go",
		stars: 128,
		forks: 14,
		issues: 23,
		pulls: 7
	},
	{
		name: "docs",
		repoDid: "did:plc:organization-repo-docs",
		ownerHandle: "user.tld",
		description: "User and operator documentation.",
		createdAt: "2025-02-18T15:40:00.000Z",
		language: "JavaScript",
		stars: 19,
		forks: 3,
		issues: 5,
		pulls: 2
	},
	{
		name: "design",
		repoDid: "did:plc:organization-repo-design",
		ownerHandle: "user.tld",
		description: "Design system and brand assets.",
		createdAt: "2025-06-02T11:05:00.000Z",
		stars: 8,
		forks: 1,
		issues: 4,
		pulls: 1
	}
];
