import type { CommitSummary } from "#lib/components/repo/types.ts";

export const commit = (index: number): CommitSummary => ({
	hash: `${String(index).padStart(8, "0")}56789abcdef0123456789abcdef01234567`.slice(0, 40),
	shortHash: String(index).padStart(8, "0"),
	subject: `commit number ${index}`,
	body: index === 1 ? "a longer explanation hidden behind the disclosure." : "",
	authorName: "alice",
	authorEmail: "alice@tangled.org",
	when: "2026-07-28T09:00:00Z"
});

export const skeletonCommits = Array.from({ length: 60 }, (_, index) => commit(index + 1));
