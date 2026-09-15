<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullDiscussion from "$lib/components/repo/pulls/PullDiscussion.svelte";
	import { sampleComments, sampleMarkup } from "$fixtures/comments";
	import { pipelinesByCommitHash } from "$fixtures/pipelines";
	import type { CommentView } from "$lib/components/comment/comments";
	import type { CommitSummary } from "$lib/components/repo/types";

	type Props = ComponentProps<typeof PullDiscussion>;

	const commits: CommitSummary[] = [
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "anirudh",
			authorEmail: "anirudh@example.test",
			when: "2024-10-04T09:30:00Z"
		},
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2024-10-06T08:30:00Z"
		}
	];

	// pinned to the first commit above, to show the commit tag PullReviewComment
	// renders for a comment carrying an embed
	const pinned = {
		uri: "at://did:plc:anirudh/sh.tangled.feed.comment/pinned1",
		cid: "bafyreicustompin00000000000000000000000000000000000000000",
		rkey: "pinned1",
		authorDid: "did:plc:anirudh",
		authorHandle: "anirudh.fi",
		createdAt: "2024-10-04T11:00:00Z",
		body: "This line needs a null check before the merge.",
		bodyHtml: "<p>This line needs a null check before the merge.</p>",
		embed: { commit: commits[0].hash } as CommentView["embed"]
	};

	// two versions straddling the sample comments (2024-10-02 through 2024-11-10),
	// so the story can show both the pre-v0 slot and each version's own group
	const versions = [
		{ base: "0".repeat(40), head: commits[0].hash, createdAt: "2024-10-03T00:00:00Z" },
		{ base: commits[0].hash, head: commits[1].hash, createdAt: "2024-10-04T12:00:00Z" }
	];

	const comments = [
		sampleComments.byjp,
		sampleComments.cam,
		sampleComments.samuel,
		sampleComments.moth,
		sampleComments.anirudh,
		pinned,
		sampleComments.knowtheory,
		sampleComments.mine,
		sampleComments.anil
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiscussion",
		component: PullDiscussion,
		tags: ["autodocs"],
		args: {
			markup: sampleMarkup,
			currentVersion: 1,
			versions,
			comments,
			commits,
			onUpdateComment: async () => {}
		}
	});
</script>

{#snippet frame(args: Props)}
	<div class="w-100 bg-background-default">
		<PullDiscussion {...args} />
	</div>
{/snippet}

<!-- comments before v0 render with no version header, each version's own
     comments follow under a "v<n>" header, and only the latest version's are
     marked active -->
<Story name="Grouped by version">
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="No comments" args={{ comments: [] }}>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- `filter` narrows to comments pinned to a given commit (or unpinned) -- here
     it drops the comment pinned to commits[0], leaving the rest untouched -->
<Story
	name="Filtered out a commit's comments"
	args={{ filter: (commit: CommitSummary) => commit.hash !== commits[0].hash }}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="With pipeline status per version"
	args={{
		pipelineStatuses: Promise.resolve(
			pipelinesByCommitHash(versions.map((version) => version.head))
		)
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>
