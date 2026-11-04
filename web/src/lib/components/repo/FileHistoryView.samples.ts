import type { CommitSummary } from "#lib/components/repo/types.ts";

export const historyCommit = (index: number, when: string): CommitSummary => ({
	hash: `${String(index).padStart(8, "0")}56789abcdef0123456789abcdef01234567`.slice(0, 40),
	shortHash: String(index).padStart(8, "0"),
	subject: `commit number ${index}`,
	body: index === 1 ? "a longer explanation hidden behind the disclosure." : "",
	authorName: "alice",
	authorEmail: "alice@tangled.org",
	when
});

export const skeletonHistoryCommits = Array.from({ length: 50 }, (_, index) =>
	historyCommit(index + 1, "2026-08-28T09:00:00Z")
);
