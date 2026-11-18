<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import { sampleMarkup, sampleCommentPage } from "#fixtures/comments.ts";
	import IssueThreadView, {
		type IssueData
	} from "#lib/components/repo/issues/IssueThreadView.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import type { CanonicalResourceUri, Did } from "@atcute/lexicons/syntax";

	const ISSUE_URI: CanonicalResourceUri = "at://did:plc:author/org.tangled.track.ticket/3issue";
	const ISSUE_AUTHOR: Did = "did:plc:author";

	const issue: IssueData = {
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
	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3repo",
		rkey: "3repo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "bob.test",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		private: false,
		git: { defaultBranch: "main", isEmpty: false }
	};
	const flaggedIssue: IssueData = {
		...issue,
		moderation: { level: "warn", target: ISSUE_URI }
	};
	const hiddenAuthorIssue: IssueData = {
		...issue,
		moderation: { level: "hide", target: ISSUE_AUTHOR }
	};
	const assignedIssue: IssueData = {
		...issue,
		assignees: [
			{ did: "did:plc:alice", handle: "alice.tngl.sh" },
			{ did: "did:plc:charlie", handle: "charlie.tngl.sh" }
		]
	};
	const offersNoSubscription = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
		const canvas = within(canvasElement);
		await canvas.findByText(issue.title);
		await expect(canvas.queryAllByTestId("toggleSubscription")).toEqual([]);
	};
	const { Story } = defineMeta({ title: "Repo/Issues/IssueThreadView" });
</script>

<Story name="Skeleton fixture" asChild parameters={{ auth: true, notifications: true }}>
	<IssueThreadView {issue} comments={sampleCommentPage} markup={sampleMarkup} {repo} />
</Story>

<Story
	name="Private repo"
	asChild
	parameters={{ auth: true, notifications: true }}
	play={offersNoSubscription}
>
	<IssueThreadView
		{issue}
		comments={sampleCommentPage}
		markup={sampleMarkup}
		repo={{ ...repo, private: true }}
	/>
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

<Story
	name="Multiple assignees"
	asChild
	parameters={{ auth: true, notifications: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const field = canvas.getByRole("button", { name: "Assignees" });
		await expect(field).toHaveTextContent("alice.tngl.sh, charlie.tngl.sh");
		await userEvent.click(field);
		const options = await canvas.findAllByRole("option");
		await expect(options.filter((option) => option.ariaSelected === "true")).toHaveLength(2);
	}}
>
	<IssueThreadView
		issue={assignedIssue}
		comments={sampleCommentPage}
		markup={sampleMarkup}
		{repo}
		canPush
	/>
</Story>

<Story name="Multiple assignees read-only" asChild parameters={{ auth: true, notifications: true }}>
	<IssueThreadView
		issue={assignedIssue}
		comments={sampleCommentPage}
		markup={sampleMarkup}
		{repo}
	/>
</Story>

<Story
	name="Close offers completed"
	asChild
	parameters={{ auth: true, notifications: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Close options" }));
		const completed = await canvas.findByRole("menuitem", { name: "Mark as completed" });
		await waitFor(() => expect(completed).toBeVisible());
		await expect(canvas.getAllByRole("menuitem")).toHaveLength(1);
	}}
>
	<IssueThreadView {issue} comments={sampleCommentPage} markup={sampleMarkup} {repo} canPush />
</Story>
