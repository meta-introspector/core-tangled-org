<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { sampleMarkup, sampleCommentPage } from "#fixtures/comments.ts";
	import IssueThreadView, {
		type IssueData
	} from "#lib/components/repo/issues/IssueThreadView.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import type { CommentPage, CommentView } from "#lib/components/comment/comments.ts";
	import type { CanonicalResourceUri, Did } from "@atcute/lexicons/syntax";

	const ISSUE_URI: CanonicalResourceUri = "at://did:plc:duskyelf/org.tangled.track.ticket/4756";
	const ISSUE_AUTHOR: Did = "did:plc:duskyelf";

	const issueBody = `> After renaming my repo I can't clone it with the new name. The old name works fine.

<details open><summary>the discord message</summary>

\`\`\`
$ git clone duskyelf.com@tangled.org:r0chd.pl/wren
Cloning into 'wren'...
knot: repository not found
fatal: Could not read from remote repository.
\`\`\`

</details>

This repo is [\`r0chd.pl/wren\`](https://tangled.org/r0chd.pl/wren), renamed from \`r0chd.pl/wisp\`. The appview resolves the new name, so the web page works. knot1's own registry still only knows \`r0chd.pl/wisp\`, so clones by name have to use \`r0chd.pl/wisp\`. Cloning by the repo DID still works: \`git@tangled.org:did:plc:ifzzucji4u26fi6zbytvcvgc\`.

\`\`\`
GET https://knot1.tangled.sh/did:plc:fnisooa4grtasycojol44ezq/wren/info/refs?service=git-upload-pack 404
GET https://knot1.tangled.sh/did:plc:fnisooa4grtasycojol44ezq/wisp/info/refs?service=git-upload-pack 200
\`\`\`

The other four repos on the account have the same problem: \`apogee\`, \`sessiond-seatd\`, \`sessiond-hooks\` and \`libudev-zero-rs\`.`;

	const issue: IssueData = {
		uri: ISSUE_URI,
		cid: "bafyissue",
		rkey: "4756",
		title: "knot: clone by the new name 404s when the registry missed the rename",
		body: issueBody,
		state: "open",
		authorDid: ISSUE_AUTHOR,
		authorHandle: "duskyelf.com",
		createdAt: "2026-11-13T00:00:00Z",
		assignees: [],
		reactions: []
	};

	const investigation: CommentView = {
		uri: "at://did:plc:duskyelf/sh.tangled.feed.comment/3investigation",
		cid: "bafyinvestigation",
		rkey: "3investigation",
		authorDid: ISSUE_AUTHOR,
		authorHandle: "duskyelf.com",
		createdAt: "2026-11-13T01:00:00Z",
		body: `## investigation …

knot1 switched to knot-rs on 2026-07-28 ([infra \`2015030\`](https://tangled.org/tangled.org/infra/commit/2015030)), one day after knot2 landed in the monorepo ([\`b98ef54e0\`](https://tangled.org/tangled.org/core/commit/b98ef54e0)). The knot had no manifest surface to receive a rename until 2026-10-13 ([\`0ca4b20cf\`](https://tangled.org/tangled.org/core/commit/0ca4b20cf)), and the web only started writing the manifest on rename on 2026-10-19 ([\`146b8d529\`](https://tangled.org/tangled.org/core/commit/146b8d529)), so every rename in between only changed the appview. On this account the last rename the registry kept is 2026-07-18 and the first it missed is 2026-08-01.

The manifests say the right name because the one-time 2026-10-28 foster pull wrote them ([lib.rs:513](https://tangled.org/tangled.org/core/blob/master/lib.rs#L513)), not a settings save. That pull copies cobs and reconciles the chain without a rename ([handover.rs:1187](https://tangled.org/tangled.org/core/blob/master/handover.rs#L1187)), and the five manifests here each have one version written that day. Boot only reconciles policy ([materialize.rs:135](https://tangled.org/tangled.org/core/blob/master/materialize.rs#L135)).

## A possible fix?

Reconcile \`declaration.name\` with the registry at boot, next to \`reconcile_policy\`, and keep the old name as the alias`
	};

	const comments: CommentPage = {
		inputs: [{ comment: investigation, replyTo: null }],
		cursor: null,
		total: 1
	};
	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3repo",
		rkey: "3repo",
		name: "core",
		ownerDid: "did:plc:owner",
		ownerHandle: "tangled.org",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		git: { defaultBranch: "master", isEmpty: false }
	};
	const flaggedIssue: IssueData = {
		...issue,
		moderation: { level: "warn", target: ISSUE_URI }
	};
	const hiddenAuthorIssue: IssueData = {
		...issue,
		moderation: { level: "hide", target: ISSUE_AUTHOR }
	};
	const { Story } = defineMeta({ title: "Repo/Issues/IssueThreadView" });
</script>

<Story name="Skeleton fixture" asChild parameters={{ auth: true, notifications: true }}>
	<IssueThreadView {issue} {comments} markup={sampleMarkup} {repo} />
</Story>

<Story name="Flagged issue" asChild parameters={{ auth: true, notifications: true }}>
	<IssueThreadView
		issue={flaggedIssue}
		comments={sampleCommentPage}
		markup={sampleMarkup}
		{repo}
	/>
</Story>

<Story name="Hidden author" asChild parameters={{ auth: true, notifications: true }}>
	<IssueThreadView
		issue={hiddenAuthorIssue}
		comments={sampleCommentPage}
		markup={sampleMarkup}
		{repo}
	/>
</Story>
