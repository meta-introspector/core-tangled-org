import type { ComponentProps } from "svelte";
import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
import { NO_ACCESS } from "#lib/api/access.ts";
import { NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
import { recordKeyOf } from "#lib/api/syntax.ts";
import type { CommentView } from "#lib/components/comment/comments.ts";
import type IssueThreadView from "#lib/components/repo/issues/IssueThreadView.svelte";
import { pierreCodeViewOptions } from "#lib/components/repo/pierre.ts";
import { DISCUSSION_WIDTH } from "#lib/components/repo/pulls/discussionWidth.ts";
import type PullViewPage from "#routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewPage.svelte";
import { counts, fern, moss, repo } from "#routes/settings/appearance/samples/repo.ts";

const createdAt = "2026-10-05T09:00:00Z";
const markup = { repo: `${repo.ownerHandle}/${repo.name}`, ref: "main" };
const uri = (collection: string, key: string) =>
	`at://${repo.repoDid}/${collection}/${key}` as const;
const ticket = (key: string) => uri("org.tangled.track.ticket", key);
const comment = (rkey: string, author: typeof moss | typeof fern, body: string): CommentView => ({
	uri: uri("org.tangled.feed.comment", rkey),
	rkey,
	body,
	authorDid: author.did,
	authorHandle: author.handle,
	createdAt
});
const question = comment("1", fern, "What should the empty greeting say?");
const answer = comment("2", moss, "Hello, world! That matches the example in the README.");
const title = "Default empty names to world";
const base = "33b76229daa25c12c34441a651d5b3b48729135d";
const head = "a65be99a3f270818f120239702f828668ff4ed7a";
export const ciStatuses = {
	[head]: {
		id: "43",
		sha: head,
		createdAt,
		trigger: { kind: "pull_request", sourceLabel: "empty-name", targetRef: "main" },
		workflows: [{ name: "test", status: "blocked", duration: 0 }]
	}
} satisfies CommitStatuses;
const version = {
	uri: uri("org.tangled.review.patch", "1"),
	base,
	head,
	repo: repo.repoDid,
	createdAt
};
const path = "src/greet.ts";
const changes = { insertions: 1, deletions: 1 };
const stat = { ...changes, files_changed: 1 };
const file = {
	name: path,
	contents: "export function greet(name: string) {\n  return `Hello, ${name}!`;\n}\n"
};

type SsrDiff = NonNullable<ComponentProps<typeof PullViewPage>["ssrDiff"]>;
async function renderDiff(): Promise<SsrDiff> {
	const { preloadDiffHTML } = await import("@pierre/diffs/ssr");
	const prerenderedHTML = await preloadDiffHTML({
		oldFile: file,
		newFile: { ...file, contents: file.contents.replace("${name}", '${name || "world"}') },
		options: { ...pierreCodeViewOptions("unified"), renderCustomHeader: () => undefined }
	});
	return {
		diff: {
			stat,
			contents: { oldRef: base, newRef: head },
			files: [{ key: path, name: path, kind: "changed", lines: 4, stat: changes }]
		},
		html: new Map([[path, prerenderedHTML]])
	};
}
let patch: Promise<SsrDiff> | undefined;
export const pullDiff = () => (patch ??= renderDiff());

export const issueData = (origin: string): ComponentProps<typeof IssueThreadView> => ({
	repo,
	markup,
	issue: {
		uri: ticket("42"),
		rkey: "42",
		state: "open",
		createdAt,
		title: "Empty names leave a dangling comma",
		body: `Calling \`greet("")\` prints \`Hello, !\`. An empty name should give us a complete greeting.\n\nProposed fix: [${title} #43](${origin}/${markup.repo}/pulls/43).`,
		authorDid: fern.did,
		authorHandle: fern.handle,
		assignees: [moss],
		reactions: []
	},
	comments: {
		inputs: [
			{ comment: question, replyTo: null },
			{ comment: answer, replyTo: question.uri }
		],
		cursor: null,
		total: 2
	}
});

export const pullData = (origin: string): Awaited<ComponentProps<typeof PullViewPage>["data"]> => ({
	repo,
	markup,
	view: { mode: "diff", version: 0, base, head },
	uri: ticket("43"),
	publicConfig: { bobbinUrl: "https://bobbin.invalid", fosterKnotUrl: "", ogreUrl: "" },
	counts,
	viewerAccess: NO_ACCESS,
	labels: NO_SUBJECT_LABELS,
	ogStat: stat,
	discussionWidth: DISCUSSION_WIDTH,
	panels: { treeOpen: false, discussionOpen: true, stickyBar: true },
	pull: {
		uri: ticket("43"),
		cid: "bafyreib2rxk3rh6kzwq6yhkp6bd4vjxj3xj2xj2xj2xj2xj2xj2xj2xj2a",
		rkey: recordKeyOf("43"),
		title,
		body: `Fall back to **world** when the name is empty. Fixes [#42](${origin}/${markup.repo}/issues/42).`,
		summary: title,
		mentions: undefined,
		state: "open",
		createdAt,
		author: moss,
		assignees: [],
		targetBranch: "main",
		source: { repo: repo.repoDid, branch: "empty-name" },
		sourceFork: undefined,
		versions: [version],
		reactions: []
	},
	commits: [
		{
			hash: head,
			parent: base,
			shortHash: head.slice(0, 7),
			subject: title,
			body: "",
			authorName: "Moss",
			authorEmail: "moss@garden.example",
			when: createdAt,
			commentCount: 0
		}
	],
	comments: [comment("3", fern, "Named greetings still work. Thanks for fixing this!")],
	commentsCursor: null,
	commentCount: 1,
	commentsFailed: false,
	commitsFailed: false,
	versionsFailed: false
});
