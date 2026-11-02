import type { CommitSummary } from "#lib/components/repo/types.ts";

export const commit: CommitSummary = {
	hash: "0123456789abcdef0123456789abcdef01234567",
	shortHash: "01234567",
	subject: "add a storybook fixture",
	body: "this body is hidden until the disclosure button is pressed.",
	authorName: "alice",
	authorEmail: "alice@tangled.org",
	when: "2026-07-28T09:00:00Z"
};
