import type { ActorIdentifier, Did, Handle } from "@atcute/lexicons/syntax";
import type { Moderation } from "#lib/api/moderationLabels.ts";
import type { TicketState } from "#lib/ticketQuery.ts";
export interface ProfileCounts {
	repos: number;
	stars: number;
	strings: number;
	followers: number;
	following: number;
	vouches: number;
}

export interface RepoCardData {
	rkey?: string;
	uri?: string;
	name: string;
	repoDid: string;
	ownerHandle: string;
	description?: string;
	knot?: string;
	createdAt: string;
	language?: string;
	stars?: number;
	forks?: number;
	issues?: number;
	pulls?: number;
	viewerStarRkey?: string | null;
	// undefined from a repo view, which doesn't say
	private?: boolean;
}

// legacy repos have no repoDid
export const repoKey = (repo: RepoCardData): string => repo.repoDid || repo.rkey || repo.name;

export interface StringCardData {
	rkey: string;
	ownerHandle: string;
	filename: string;
	description: string;
	createdAt: string;
	sizeLabel: string | null;
}

export interface FollowChange {
	viewerDid: string;
	subjectDid: string;
	following: boolean;
	rkey: string | null;
	delta: 1 | -1;
}

export interface StarChange {
	viewerDid: string;
	repoDid: string;
	starred: boolean;
	rkey: string | null;
	delta: 1 | -1;
}

export interface PersonData {
	did: Did;
	handle: Handle;
	// null means no avatar, undefined means unknown
	avatarCid?: string | null;
	description?: string;
	pronouns?: string;
	followers?: number;
	following?: number;
	viewerFollowRkey?: string | null;
	isSelf?: boolean;
}

export interface VouchData {
	uri: string;
	did: Did;
	handle: Handle;
	kind: "vouch" | "denounce";
	direction: "incoming" | "outgoing";
	reason?: string;
	createdAt: string;
}

// the viewer's own vouch on a profile, driving the vouch button state
export interface DirectVouch {
	kind: "vouch" | "denounce";
	reason?: string;
}

// an indirect vouch/denounce on a profile from someone other than the viewer
export interface NetworkVouch {
	did: Did;
	handle?: Handle;
	kind: "vouch" | "denounce";
}

// the on-demand payload behind the profile hovercard: enough to render a compact
// card without loading the full profile route
export interface ProfileCardData {
	did: Did;
	handle: Handle;
	description?: string;
	pronouns?: string;
	followers: number;
	following: number;
	viewerFollowRkey?: string | null;
	isSelf: boolean;
	moderation?: Moderation;
}

export type StarData =
	| { kind: "repo"; uri: string; createdAt: string; repo: RepoCardData }
	| { kind: "string"; uri: string; createdAt: string; string: StringCardData };

export interface ActivityRepoRef {
	repoDid: string;
	ownerDid: string;
	ownerHandle: ActorIdentifier;
	name: string;
}

export interface ActivityRepo extends ActivityRepoRef {
	forked: boolean;
	description?: string;
}

export interface ActivityCommit {
	sha: string;
	subject: string;
}

export interface ActivityCommitRepo {
	repo: ActivityRepoRef;
	commits: number;
	recent: ActivityCommit[];
}

export interface ActivityIssue {
	uri: string;
	rkey: string;
	title: string;
	state: TicketState;
	repo: ActivityRepoRef;
	commentCount: number;
	createdAt: string;
}

export interface ActivityPull {
	uri: string;
	rkey: string;
	title: string;
	state: TicketState;
	repo: ActivityRepoRef;
	commentCount: number;
	createdAt: string;
}

export interface ProfileActivityMonth {
	monthsAgo: number;
	commits: number;
	commitRepoCount: number;
	commitRepos: ActivityCommitRepo[];
	repos: ActivityRepo[];
	issues: ActivityIssue[];
	pulls: ActivityPull[];
}

export interface ProfileActivityData {
	months: ProfileActivityMonth[];
	truncated: boolean;
}
