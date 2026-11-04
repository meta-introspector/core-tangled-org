import type { MarkupContext } from "#lib/markup/index.ts";
import { sampleCommits } from "#lib/components/repo/pulls/PullCompose.samples.ts";

const base = "ffffffffffffffffffffffffffffffffffffffff";

export const sampleMarkup: MarkupContext = {
	repo: "tangled.org/core",
	ref: "main",
	host: "tangled.org"
};

export const sampleVersions = [
	{ base, head: sampleCommits[2].hash, createdAt: "2026-08-16T09:00:00Z" },
	{ base, head: sampleCommits[1].hash, createdAt: "2026-08-17T15:30:00Z" },
	{ base, head: sampleCommits[0].hash, createdAt: "2026-08-18T12:00:00Z" }
];

const body =
	"Notifications land in the sidebar, and a visit marks them read. Mentions fan out through deliberi, and the unread toggle is gone.";

export const samplePull = {
	uri: "at://did:plc:bob/sh.tangled.repo.pull/3mreview",
	cid: "bafypull",
	rkey: "3mreview",
	title: "web: wire up notifs ui",
	body,
	bodyHtml: `<p>${body}</p>`,
	state: "open" as const,
	createdAt: "2026-08-16T09:00:00Z",
	targetBranch: "main",
	author: { did: "did:plc:bob", handle: "bob.tngl.sh" }
};
