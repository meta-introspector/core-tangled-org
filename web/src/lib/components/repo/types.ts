import type { ActorIdentifier, Did } from "@atcute/lexicons/syntax";
import type { Moderation } from "#lib/api/moderationLabels.ts";
import type { GitInfo } from "#lib/api/records.ts";
import type { BranchSummary, CommitSummary, TagSummary, TreeEntrySummary } from "#lib/api/repo.ts";
import type { Label } from "#lib/components/repo/LabelPanel.svelte";

export type { BranchSummary, CommitSummary, TagSummary, TreeEntrySummary };

export interface RepoInfo {
	uri: string;
	rkey: string;
	name: string;
	ownerDid: Did;
	ownerHandle: ActorIdentifier;
	repoDid?: string;
	knot: string;
	pds?: string;
	// undefined for a did:plc, since there's no host to fetch from
	spindle?: string;
	// raw manifest value, shown when spindle is undefined
	spindleNamed?: string;
	private: boolean;
	description?: string;
	website?: string;
	topics?: string[];
	labels?: string[];
	createdAt?: string;
	source?: RepoSource;
	// plain clone url; repo.source is reserved for at-uri fork attribution
	importSource?: string;
	git?: GitInfo;
}

export type RepoHeaderInfo = RepoInfo & {
	displayDescription: { html: string; text: string } | null;
};

export type GitRepoInfo = RepoInfo & { git: GitInfo };

/** the repo this one was forked from */
export interface RepoSource {
	ownerHandle: string;
	name: string;
}

export type KnotUpgradeReason = "foster-knot";

export interface KnotInfo {
	/** foster-knot: the repo still points at the foster knot */
	needsUpgrade: KnotUpgradeReason | null;
}

export interface RepoCounts {
	stars: number;
	/** open only, same as the appview's tabs. drop the filter for the total */
	issues: number;
	/** open only, so neither completed nor closed */
	pulls: number;
	forks: number;
}

export interface LanguageSlice {
	name: string;
	size: number;
	percentage: number;
	share: number;
}

export interface IssueSummary {
	uri: string;
	rkey: string;
	title: string;
	state: "open" | "closed" | "completed";
	authorHandle: string;
	authorDid: string;
	createdAt: string;
	commentCount: number;
	labels?: Label[];
	moderation?: Moderation;
}

export type PullState = "open" | "closed" | "completed";

export interface PullSummary {
	uri: string;
	rkey: string;
	title: string;
	state: PullState;
	authorHandle: string;
	authorDid: string;
	createdAt: string;
	commentCount: number;
	labels?: Label[];
	moderation?: Moderation;
}

export type PipelineStatus =
	"blocked" | "pending" | "running" | "success" | "failed" | "timeout" | "cancelled";

export interface WorkflowSummary {
	name: string;
	status: PipelineStatus;
	duration: number;
	error?: string;
	/** absent until the spindle picks the workflow up */
	startedAt?: string;
	/** absent while the workflow is still going */
	finishedAt?: string;
}

export type PipelineTrigger =
	| { kind: "push"; targetRef: string }
	| {
			kind: "pull_request";
			targetRef: string;
			sourceLabel: string;
			/** the fork's repo did, only when the head came from another repo */
			sourceRepo?: string;
			pullPath?: string;
	  }
	| { kind: "manual"; targetRef?: string };

export type PipelineTriggerKind = PipelineTrigger["kind"];

export interface PipelineSummary {
	id: string;
	sha: string;
	createdAt: string;
	trigger: PipelineTrigger;
	workflows: WorkflowSummary[];
}
