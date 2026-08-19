// view models for the timeline rail, mirroring the appview's recents rows.

import type { PullState } from "$lib/components/repo/pulls/PullStatePill.svelte";

interface RecentBase {
	/** when the viewer last opened the page */
	visited: string;
	ownerHandle: string;
}

export type RecentItemData =
	| (RecentBase & { kind: "repo"; name: string; ownerDid?: string })
	| (RecentBase & {
			kind: "issue";
			repoName: string;
			title: string;
			issueId: number;
			open: boolean;
	  })
	| (RecentBase & {
			kind: "pull";
			repoName: string;
			title: string;
			pullId: number;
			state: PullState;
	  });

export interface BlogPost {
	slug: string;
	title: string;
	subtitle?: string;
	date: string;
}
