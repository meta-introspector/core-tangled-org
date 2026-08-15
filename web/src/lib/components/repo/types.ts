import type { BranchSummary, CommitSummary, TagSummary, TreeEntrySummary } from "$lib/api/repo";

export type { BranchSummary, CommitSummary, TagSummary, TreeEntrySummary };

export interface RepoInfo {
	uri: string;
	rkey: string;
	name: string;
	ownerDid: string;
	ownerHandle: string;
	repoDid?: string;
	knot: string;
	spindle?: string;
	description?: string;
	website?: string;
	topics?: string[];
	source?: RepoSource;
	defaultBranch: string;
}

/** the repo that is the source of this fork */
export interface RepoSource {
	ownerHandle: string;
	name: string;
}

export interface RepoCounts {
	stars: number;
	/** open issues only, the same as the appview tabs. remove the filter to get the total */
	issues: number;
	/** open pulls only, so this count includes no merged pull and no closed pull */
	pulls: number;
	forks: number;
}

export interface LanguageSlice {
	name: string;
	percentage: number;
	share: number;
}

export interface IssueSummary {
	uri: string;
	rkey: string;
	title: string;
	state: "open" | "closed";
	authorHandle: string;
	authorDid: string;
	createdAt: string;
	commentCount: number;
}

export interface PullSummary {
	uri: string;
	rkey: string;
	title: string;
	state: "open" | "closed" | "merged";
	authorHandle: string;
	authorDid: string;
	createdAt: string;
	commentCount: number;
}

/** the workflow states of the spindle, the same strings as sh.tangled.ci.pipeline */
export type PipelineStatus = "pending" | "running" | "success" | "failed" | "timeout" | "cancelled";

export interface WorkflowSummary {
	name: string;
	status: PipelineStatus;
	/** the elapsed time in milliseconds. it stays 0 until the workflow finishes */
	duration: number;
	/** the first line of the spindle error, when the workflow failed before its start */
	error?: string;
	/** missing until the spindle starts the workflow */
	startedAt?: string;
	/** missing while the workflow is still in progress */
	finishedAt?: string;
}

export type PipelineTrigger =
	| { kind: "push"; targetRef: string }
	| {
			kind: "pull_request";
			targetRef: string;
			/** the source of the head. for a fork it is `handle/repo:branch` */
			sourceLabel: string;
			/** the repo did of the fork, set only when the head comes from another repo */
			sourceRepo?: string;
			/** the pull page. it is missing after the pull record goes away */
			pullPath?: string;
	  }
	| { kind: "manual" };

export type PipelineTriggerKind = PipelineTrigger["kind"];

export interface PipelineSummary {
	id: string;
	sha: string;
	createdAt: string;
	trigger: PipelineTrigger;
	/** empty until the spindle sends its first report */
	workflows: WorkflowSummary[];
}
