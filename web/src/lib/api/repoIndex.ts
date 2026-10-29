import { ClientResponseError, createBobbinClient } from "#lib/api/client.ts";
import { resolveEmailToDid } from "#lib/api/emailDid.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import { branches as gitBranches, type GitTarget } from "#lib/api/gitclient.ts";
import { orNull } from "#lib/api/load.ts";
import { branchSummaries, type ImportState } from "#lib/api/repo.ts";
import type {
	BranchSummary,
	CommitSummary,
	LanguageSlice,
	TagSummary,
	TreeEntrySummary
} from "#lib/components/repo/types.ts";

export const COMMIT_LIMIT = 10;
export const BRANCH_LIMIT = 5;
export const TAG_LIMIT = 5;
// a knot only ever lists 100 refs, so any total we get is really a minimum
export const REF_LIMIT = 100;

export interface Attempt<T> {
	value: T | null;
	error: unknown | null;
}

export const attempt = <T>(promise: Promise<T>): Promise<Attempt<T>> =>
	promise.then(
		(value) => ({ value, error: null }),
		(error) => ({ value: null, error })
	);

const isNotSynced = (cause: unknown): boolean =>
	cause instanceof ClientResponseError && cause.error === "RepoNotFound";

export type RepoAvailability =
	"ok" | "empty" | "not-synced" | "error" | "importing" | "import-failed";

export const classifyRepoAvailability = (
	attempts: readonly { value: unknown | null; error: unknown | null }[]
): Exclude<RepoAvailability, "empty" | "importing" | "import-failed"> => {
	if (attempts.every((result) => result.value === null && isNotSynced(result.error))) {
		return "not-synced";
	}
	return attempts.every((result) => result.value === null) ? "error" : "ok";
};

export const withImportAvailability = (
	availability: RepoAvailability,
	status: ImportState | null
): RepoAvailability => {
	if (availability === "ok" || !status) {
		return availability;
	}
	return status.content === "failed" ? "import-failed" : "importing";
};

export const toLanguageSlices = (languages: { name: string; size: number }[]): LanguageSlice[] => {
	const sized = languages.filter((language) => language.size > 0);
	const total = sized.reduce((sum, language) => sum + language.size, 0);
	if (total === 0) return [];

	const slices = sized.map((language) => {
		const share = (language.size / total) * 100;
		return { name: language.name, size: language.size, share, percentage: Math.floor(share) };
	});

	const short = 100 - slices.reduce((sum, slice) => sum + slice.percentage, 0);
	[...slices]
		.sort((a, b) => (b.share % 1) - (a.share % 1) || b.share - a.share)
		.slice(0, Math.max(0, short))
		.forEach((slice) => {
			slice.percentage += 1;
		});

	return slices.sort((a, b) => b.share - a.share);
};

const FILES_CHROME = 54;
const FILE_ROW = 28;
const SECTION_CHROME = 54;
const COMMIT_ROW = 65;
const WRAPPED_SUBJECT = 20;
const SUBJECT_WRAP_LENGTH = 60;
const BRANCH_ROW = 32;
const TAG_ROW = 32;
const TAG_DETAIL_ROW = 54;
const SIDEBAR_OVERHANG = 1.5;

const sidebarSection = (rowsHeight: number) => (rowsHeight > 0 ? SECTION_CHROME + rowsHeight : 0);

export const sidebarOutgrowsFiles = (content: {
	files: TreeEntrySummary[];
	commits: CommitSummary[];
	branches: BranchSummary[];
	tags: TagSummary[];
}): boolean => {
	const commits = content.commits.reduce(
		(sum, commit) =>
			sum + COMMIT_ROW + (commit.subject.length > SUBJECT_WRAP_LENGTH ? WRAPPED_SUBJECT : 0),
		0
	);
	const tags = content.tags.reduce(
		(sum, tag, index) => sum + (tag.when || index === 0 ? TAG_DETAIL_ROW : TAG_ROW),
		0
	);
	const sidebar =
		sidebarSection(commits) +
		sidebarSection(content.branches.length * BRANCH_ROW) +
		sidebarSection(tags);
	return sidebar > (FILES_CHROME + content.files.length * FILE_ROW) * SIDEBAR_OVERHANG;
};

export const repoBranches = async (git: GitTarget) =>
	branchSummaries(await gitBranches(git, REF_LIMIT));

// for the handle and the row reads like the rest of the site. a plain git
// email that belongs to a verified signup resolves to that same did first, so
// those rows get the identical treatment.
export const withAuthorHandles = async (
	commits: CommitSummary[],
	bobbinUrl: string,
	fetch: typeof globalThis.fetch
): Promise<CommitSummary[]> => {
	let hydrated = commits;
	const emails = [
		...new Set(commits.flatMap((commit) => (commit.authorDid ? [] : [commit.authorEmail])))
	];
	if (emails.length > 0) {
		// the lookups are best-effort: a kv/route failure keeps plain emails
		const emailDids = (await orNull(resolveEmailToDid(fetch, emails))) ?? new Map();
		if (emailDids.size > 0) {
			hydrated = commits.map((commit) => {
				if (commit.authorDid) return commit;
				const did = emailDids.get(commit.authorEmail);
				return did ? { ...commit, authorDid: did } : commit;
			});
		}
	}

	const dids = [...new Set(hydrated.flatMap((commit) => commit.authorDid ?? []))];
	if (dids.length === 0) return hydrated;

	const ctx = createBobbinClient({ serviceUrl: bobbinUrl, fetch });
	const docs = await Promise.all(dids.map((did) => orNull(resolveMiniDoc(ctx, did))));
	const handles = new Map<string, string>();
	for (const doc of docs) {
		if (doc && !doc.handle.endsWith(".invalid")) handles.set(doc.did, doc.handle);
	}

	return hydrated.map((commit) =>
		commit.authorDid ? { ...commit, authorHandle: handles.get(commit.authorDid) } : commit
	);
};
