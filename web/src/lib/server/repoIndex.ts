import { error, redirect } from "@sveltejs/kit";
import { getRequestEvent } from "$app/server";
import { ClientResponseError } from "#lib/api/client.ts";
import {
	branch as gitBranch,
	branches as gitBranches,
	gitTarget,
	hasGit,
	languages as gitLanguages,
	log as gitLog,
	requireGit,
	tags as gitTags,
	tree as gitTree
} from "#lib/api/gitclient.ts";
import { toMirrorCommitSummary } from "#lib/api/knotmirror.ts";
import { isSpaceUpdating, orNull, parallel, stream, toHttpError } from "#lib/api/load.ts";
import {
	branchSummaries,
	importState,
	sortTreeEntries,
	tagsByCommitHash,
	toTagSummary,
	toTreeCommitSummary,
	toTreeEntrySummary,
	type ImportState
} from "#lib/api/repo.ts";
import {
	attempt,
	BRANCH_LIMIT,
	classifyRepoAvailability,
	COMMIT_LIMIT,
	isEmptyOverview,
	REF_LIMIT,
	sectionData,
	TAG_LIMIT,
	toLanguageSlices,
	type RepoAvailability,
	withAuthorHandles
} from "#lib/api/repoIndex.ts";
import { retryAfterMs } from "#lib/api/retryAfter.ts";
import type { RepoInfo } from "#lib/components/repo/types.ts";
import { blobHref } from "#lib/components/repo/urls.ts";

export interface RepoParent {
	publicConfig: { bobbinUrl: string };
	repo: RepoInfo | Promise<RepoInfo>;
}

export interface RepoLoadEvent {
	url: URL;
}

const currentFirst = <T extends { name: string }>(branches: T[], ref: string): T[] => {
	const current = branches.find((branch) => branch.name === ref);
	return current ? [current, ...branches.filter((branch) => branch !== current)] : branches;
};

// the knot sends a readme with empty fields when a directory has none
const readmeOf = (tree: { readme?: { filename: string; contents: string } }) => {
	const readme = tree.readme;
	return readme?.filename ? readme : null;
};

export interface RepoIndexOptions {
	requireRef?: boolean;
	importStatus?: boolean;
}

// `/tree/{ref}` is this same page at another ref, so they share a load
export const loadRepoIndex = (
	parent: RepoParent,
	ref?: string,
	// a ref from the url has to resolve or a typo looks like a repo with no
	// files. the default branch renders whatever the knot managed to answer
	{ requireRef = false, importStatus: withImportStatus = false }: RepoIndexOptions = {}
) => {
	const { fetch } = getRequestEvent();
	const repoP = Promise.resolve(parent.repo);

	const languageResult = repoP.then(async (repo) => {
		if (!hasGit(repo)) return null;
		const targetRef = ref ?? repo.git.defaultBranch;
		if (targetRef === repo.git.defaultBranch && repo.git.languages) {
			return { value: { languages: repo.git.languages }, error: null };
		}
		return attempt(gitLanguages(gitTarget(parent.publicConfig, repo, fetch), targetRef));
	});

	const content = repoP.then(async (repo) => {
		if (requireRef) requireGit(repo);
		if (!hasGit(repo)) return null;
		const targetRef = ref ?? repo.git.defaultBranch;
		const git = gitTarget(parent.publicConfig, repo, fetch);

		const results = await parallel({
			tree: attempt(gitTree(git, { ref: targetRef, includeLastCommit: true })),
			log: attempt(gitLog(git, { ref: targetRef, limit: COMMIT_LIMIT })),
			branch: attempt(gitBranch(git, targetRef)),
			branches: attempt(gitBranches(git, REF_LIMIT)),
			tags: attempt(gitTags(git, REF_LIMIT))
		});

		const causes = [...Object.values(results), await languageResult].map(
			(result) => result?.error
		);
		const updating = causes.find(isSpaceUpdating);
		if (updating) toHttpError(updating);

		const transient = causes.filter(
			(cause): cause is ClientResponseError =>
				cause instanceof ClientResponseError &&
				(cause.status === 429 || cause.status === 503)
		);
		const retryAfter = transient.length
			? Math.max(
					...transient.map((cause) => retryAfterMs(cause.headers.get("retry-after")) ?? 0)
				)
			: undefined;

		if (requireRef && retryAfter === undefined && results.tree.value === null) {
			const cause = results.tree.error;
			if (!(cause instanceof ClientResponseError && cause.status === 404)) {
				toHttpError(cause, "Could not load tree");
			}
			if (results.branches.value?.branches.length || results.tags.value?.tags.length) {
				error(404, `${targetRef} does not exist in this repository`);
			}
		}

		const { tree, log } = results;
		const availability: RepoAvailability =
			retryAfter !== undefined
				? "retrying"
				: isEmptyOverview({
							ref,
							isEmpty: repo.git.isEmpty,
							tree,
							branches: results.branches
					  })
					? "empty"
					: classifyRepoAvailability([tree, log, results.branches]);
		const files = tree.value && {
			entries: sortTreeEntries(tree.value.files.map(toTreeEntrySummary)),
			readme: readmeOf(tree.value)
		};
		const commits =
			log.value &&
			(await withAuthorHandles(
				log.value.commits.map(toMirrorCommitSummary),
				parent.publicConfig.bobbinUrl,
				fetch
			));
		const branches = results.branches.value && branchSummaries(results.branches.value);
		const tags = results.tags.value?.tags.map(toTagSummary) ?? null;

		return {
			ref: targetRef,
			availability,
			...(retryAfter !== undefined && { retryAfter }),
			files: sectionData(files),
			commits: sectionData(commits),
			tagsByCommit: commits && tags ? tagsByCommitHash(commits, tags) : {},
			totalCommits: results.branch.value?.totalCommits,
			branches: sectionData(
				branches && currentFirst(branches, targetRef).slice(0, BRANCH_LIMIT)
			),
			totalBranches: results.branches.value?.total ?? branches?.length,
			tags: sectionData(tags && tags.slice(0, TAG_LIMIT)),
			totalTags: results.tags.value?.total ?? tags?.length,
			// the switcher needs every ref, not just the visible slice
			refs: {
				branches: branches?.map((branch) => branch.name),
				tags: tags?.map((tag) => tag.name)
			}
		};
	});

	const languages = languageResult.then((result) =>
		toLanguageSlices(result?.value?.languages ?? [])
	);

	const importStatusP = withImportStatus
		? repoP.then(async (repo): Promise<ImportState | null> => {
				if (repo.private || !repo.importSource || !hasGit(repo)) return null;
				const state = await orNull(importState(repo, { fetch }));
				return state ? { ...state, source: repo.importSource } : null;
			})
		: Promise.resolve(null);

	return {
		ref: ref ?? "",
		content: stream(content),
		languages: stream(languages),
		importStatus: stream(importStatusP)
	};
};

export const loadRepoTree = (
	event: RepoLoadEvent & { params: { handle: string; repo: string } },
	parent: RepoParent,
	ref: string,
	path: string
) => {
	const { fetch } = getRequestEvent();
	const repoP = Promise.resolve(parent.repo);

	const loaded = repoP.then(async (repo) => {
		const git = gitTarget(parent.publicConfig, requireGit(repo), fetch);
		const result = await gitTree(git, { ref, path, includeLastCommit: true }).catch(
			(cause: unknown) => {
				if (
					cause instanceof ClientResponseError &&
					cause.status === 404 &&
					cause.error === "NotATree"
				) {
					redirect(307, blobHref(event.params.handle, event.params.repo, ref, path));
				}
				return toHttpError(cause, "Could not load tree");
			}
		);
		const files = sortTreeEntries(result.files.map(toTreeEntrySummary));

		// the same author resolution the blob page and commit log give their commits, so
		// the panel shows the account's avatar and handle rather than the raw git name
		const [lastCommit = null] = result.lastCommit
			? await withAuthorHandles(
					[toTreeCommitSummary(result.lastCommit)],
					parent.publicConfig.bobbinUrl,
					fetch
				)
			: [];

		return { files, readme: readmeOf(result), lastCommit };
	});

	return {
		ref,
		path,
		tree: stream(loaded)
	};
};
