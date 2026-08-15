import { error } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { branches as listBranches, gitTarget } from "$lib/api/gitclient";
import { listCommits, toMirrorCommitSummary } from "$lib/api/gitmirror";
import {
	defaultSourceBranch,
	defaultTargetBranch,
	parseSource,
	sortBranchesByRecency,
	sourceBranchChoices,
	type PullSource
} from "$lib/api/pullCompose";
import { listRepos } from "$lib/api/records";
import { repoNameOf, sortBranches, toBranchSummary } from "$lib/api/repo";
import type { Did } from "@atcute/lexicons/syntax";
import type { BranchEntry, CommitSummary } from "$lib/api/repo";
import type { PageLoad } from "./$types";

const BRANCH_LIMIT = 500;
const COMMIT_LIMIT = 100;

/** one of the viewer's forks, as the fork picker needs it */
export interface ForkOption {
	uri: string;
	repoDid: string;
	name: string;
	knot: string;
}

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoDid = parent.repo.repoDid;
	if (!repoDid) error(404, "This repository has not been indexed yet");

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const params = event.url.searchParams;
	const source: PullSource = parseSource(params.get("source")) ?? "branch";
	const viewerDid = parent.auth?.did;

	const noBranches: BranchEntry[] = [];
	const noForks: ForkOption[] = [];
	const [branchList, forkList] = await Promise.all([
		listBranches(gitTarget(parent.publicConfig, parent.repo, event.fetch), BRANCH_LIMIT)
			.then((page) => page.branches ?? [])
			.catch(() => noBranches),
		viewerDid
			? listRepos(ctx, viewerDid, { limit: 100 })
					.then((page) =>
						page.items
							// `source` is any uri. an at-uri means a fork, and any other uri
							// means an import. resolveSource in the repo layout uses the
							// same test
							.filter(
								(item) =>
									item.value.source?.startsWith("at://") && item.value.repoDid
							)
							.map((item): ForkOption => ({
								uri: item.uri,
								// SAFETY: the filter above kept only items that carry a repoDid.
								repoDid: item.value.repoDid as string,
								name: repoNameOf(item),
								knot: item.value.knot
							}))
					)
					.catch(() => noForks)
			: Promise.resolve(noForks)
	]);

	let fork = params.get("fork") ?? "";
	if (source === "fork" && !fork && forkList.length === 1) fork = forkList[0].repoDid;
	const forkRepo = forkList.find((entry) => entry.repoDid === fork);

	let prefillError = "";
	let forkBranches: BranchEntry[] = [];
	if (source === "fork" && forkRepo) {
		try {
			const page = await listBranches(
				gitTarget(
					parent.publicConfig,
					{ uri: forkRepo.uri, repoDid: forkRepo.repoDid },
					event.fetch
				),
				BRANCH_LIMIT
			);
			forkBranches = sortBranchesByRecency(page.branches ?? []);
		} catch (cause) {
			prefillError = cause instanceof Error ? cause.message : String(cause);
		}
	}

	const sourceBranches = sourceBranchChoices(branchList);
	const targetBranch = defaultTargetBranch(branchList, params.get("targetBranch") ?? "");
	const sourceBranch = defaultSourceBranch(
		source,
		params.get("sourceBranch") ?? "",
		sourceBranches,
		forkBranches
	);

	const sourceRepoDid = fork || repoDid;
	const hasComparison = Boolean(sourceRepoDid && sourceBranch && targetBranch);

	let commits: CommitSummary[] = [];
	let commitsError = "";
	if (hasComparison && source !== "patch") {
		try {
			// SAFETY: sourceRepoDid is a repo record's own did, minted and served by bobbin.
			const page = await listCommits(ctx, {
				repo: sourceRepoDid as Did,
				ranges: [`${targetBranch}..${sourceBranch}`],
				limit: COMMIT_LIMIT
			});
			commits = page.commits.map(toMirrorCommitSummary);
		} catch (cause) {
			commitsError = cause instanceof Error ? cause.message : String(cause);
		}
	}

	return {
		commits,
		commitsError,
		sourceRepoPath: forkRepo
			? `${parent.auth?.handle ?? parent.repo.ownerHandle}/${forkRepo.name}`
			: `${parent.repo.ownerHandle}/${parent.repo.name}`,
		branches: sortBranches(branchList.map(toBranchSummary)),
		sourceBranches,
		forkBranches,
		forks: forkList,
		source,
		sourceBranch,
		targetBranch,
		fork,
		patch: params.get("patch") ?? "",
		sourceRepoDid,
		sourceKnot: forkRepo?.knot ?? parent.repo.knot,
		showDetails: hasComparison,
		prefillError
	};
};
