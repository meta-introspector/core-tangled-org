<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { sampleMarkup, sampleCommentPage } from "#fixtures/comments.ts";
	import IssueThreadView, {
		type IssueData
	} from "#lib/components/repo/issues/IssueThreadView.svelte";
	import {
		ISSUE_AUTHOR,
		ISSUE_URI,
		issue,
		issueRepo as repo
	} from "#lib/components/repo/issues/IssueThreadView.samples.ts";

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
	<IssueThreadView {issue} comments={sampleCommentPage} markup={sampleMarkup} {repo} />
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
