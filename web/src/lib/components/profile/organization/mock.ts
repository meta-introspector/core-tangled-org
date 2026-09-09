import type { PersonData } from "$lib/components/profile/types";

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
