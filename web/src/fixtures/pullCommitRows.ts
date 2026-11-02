import type { CommitSummary } from "#lib/components/repo/types.ts";

export const commitRows: CommitSummary[] = [
	{
		hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
		shortHash: "d4e5f6a7",
		subject: "tidy diff toolbar spacing",
		body: "",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when: "2026-08-20T15:00:00Z",
		changeId: "zsuskuln"
	},
	{
		hash: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
		shortHash: "c3d4e5f6",
		subject: "fix pierre hydrate leak on version switch",
		body: "reuses `{#key diff}` so the fill pool tears down cleanly.",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when: "2026-08-20T14:30:00Z",
		changeId: "rlvkpxrz"
	},
	{
		hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
		shortHash: "b2c3d4e5",
		subject: "add interdiff change-id narrowing",
		body: "",
		authorName: "bob",
		authorEmail: "bob@tangled.org",
		when: "2026-08-19T11:00:00Z",
		changeId: "kkmtprmw"
	},
	{
		// a repo without jj change ids has no stable identity to narrow to
		hash: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0",
		shortHash: "a1b2c3d4",
		subject: "wip: sketch pull diff toolbar",
		body: "",
		authorName: "bob",
		authorEmail: "bob@tangled.org",
		when: "2026-08-18T09:00:00Z"
	}
];
