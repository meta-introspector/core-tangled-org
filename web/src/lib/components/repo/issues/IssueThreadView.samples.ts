import type { IssueData } from "#lib/components/repo/issues/IssueThreadView.svelte";
import type { RepoInfo } from "#lib/components/repo/types.ts";
import type { CanonicalResourceUri, Did } from "@atcute/lexicons/syntax";
import type { CommentPage, CommentThread, CommentView } from "#lib/components/comment/comments.ts";
import type { MarkupContext } from "#lib/markup/index.ts";

export const ISSUE_URI: CanonicalResourceUri =
	"at://did:plc:author/org.tangled.track.ticket/3issue";
export const ISSUE_AUTHOR: Did = "did:plc:author";

export const issue: IssueData = {
	uri: ISSUE_URI,
	cid: "bafyissue",
	rkey: "3issue",
	title: "Generate loading geometry from the real issue thread",
	body: "The skeleton should preserve the issue header, metadata, body, comments, and panel chrome.",
	state: "open",
	authorDid: ISSUE_AUTHOR,
	authorHandle: "bob.tngl.sh",
	createdAt: "2026-08-19T12:00:00Z",
	assignees: [],
	reactions: []
};
export const issueRepo: RepoInfo = {
	uri: "at://did:plc:repo/sh.tangled.repo.repo/3repo",
	rkey: "3repo",
	name: "tangled",
	ownerDid: "did:plc:owner",
	ownerHandle: "bob.test",
	repoDid: "did:plc:repo",
	knot: "knot1.tangled.sh",
	git: { defaultBranch: "main", isEmpty: false }
};

export const issueMarkup: MarkupContext = {
	repo: "tangled.org/core",
	ref: "main",
	host: "tangled.org"
};

const comment = (rkey: string, authorHandle: string, body: string): CommentView => ({
	uri: `at://did:plc:${rkey}/sh.tangled.feed.comment/${rkey}`,
	cid: "bafycomment",
	rkey,
	authorDid: `did:plc:${rkey}`,
	authorHandle,
	createdAt: "2026-08-19T12:00:00Z",
	body
});

const issueThreads: CommentThread[] = [
	{
		self: comment(
			"erin",
			"erin.tngl.sh",
			"I can reproduce this on the latest build, the header jumps when the comments arrive."
		),
		replies: [
			comment("frank", "frank.tngl.sh", "Same here, it only happens on slow connections."),
			comment("grace", "grace.tngl.sh", "A fix is up for review.")
		]
	},
	{
		self: comment("ivan", "ivan.tngl.sh", "Closing once the fix lands on main."),
		replies: []
	}
];

export const issueComments: CommentPage = {
	inputs: issueThreads.flatMap(({ self, replies }) => [
		{ comment: self, replyTo: null },
		...replies.map((comment) => ({ comment, replyTo: self.uri }))
	]),
	cursor: null,
	total: issueThreads.reduce((count, { replies }) => count + 1 + replies.length, 0)
};
