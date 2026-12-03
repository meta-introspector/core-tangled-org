<script module lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import PullDiscussion from "#lib/components/repo/pulls/PullDiscussion.svelte";
	import PullDiscussionArrivalFixture from "#lib/components/repo/pulls/PullDiscussionArrivalFixture.svelte";
	import { expectSmoothArrival } from "#storybook/arrival.ts";
	import { freshComment, sampleComments, sampleMarkup } from "#fixtures/comments.ts";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommentView } from "#lib/components/comment/comments.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import type {
		ReactionGroup,
		ReactionKind,
		Reactor
	} from "#lib/components/reaction/reactions.ts";

	type Props = ComponentProps<typeof PullDiscussion>;

	const commits: CommitSummary[] = [
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "bob",
			authorEmail: "bob@tangled.org",
			when: "2024-10-04T09:30:00Z"
		},
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "charlie",
			authorEmail: "charlie@tangled.org",
			when: "2024-10-06T08:30:00Z"
		}
	];

	// pinned to the first commit above, to show the commit tag PullReviewComment
	// renders for a comment carrying an embed
	const pinned = {
		uri: "at://did:plc:bob/sh.tangled.feed.comment/pinned1",
		cid: "bafyreicustompin00000000000000000000000000000000000000000",
		rkey: "pinned1",
		authorDid: "did:plc:bob",
		authorHandle: "bob.tngl.sh",
		createdAt: "2024-10-04T11:00:00Z",
		body: "This line needs a null check before the merge.",
		embed: { commit: commits[0].hash } as CommentView["embed"]
	};

	// two versions straddling the sample comments (2024-10-02 through 2024-11-10),
	// so the story can show both the pre-v0 slot and each version's own group
	const versions = [
		{ base: "0".repeat(40), head: commits[0].hash, createdAt: "2024-10-03T00:00:00Z" },
		{ base: commits[0].hash, head: commits[1].hash, createdAt: "2024-10-04T12:00:00Z" }
	];

	const comments = [
		sampleComments.erin,
		sampleComments.frank,
		sampleComments.grace,
		sampleComments.heidi,
		sampleComments.bob,
		pinned,
		sampleComments.ivan,
		sampleComments.mine,
		sampleComments.judy
	];

	const reactor = (name: string): Reactor => ({
		did: `did:plc:${name}`,
		handle: `${name}.tngl.sh`
	});

	const group = (kind: ReactionKind, names: string[]): ReactionGroup => ({
		kind,
		count: names.length,
		users: names.map(reactor),
		isReacted: names.includes("alice"),
		...(names.includes("alice")
			? { viewerReaction: { uri: `at://did:plc:alice/org.tangled.feed.reaction/${kind}` } }
			: {})
	});

	const withReactions = (comment: CommentView, reactions: ReactionGroup[]): CommentView => ({
		...comment,
		reactions
	});

	const reacted = [
		withReactions(sampleComments.erin, [group("👎", ["frank", "heidi"]), group("😆", ["bob"])]),
		sampleComments.frank,
		withReactions(sampleComments.grace, [
			group("👍", ["alice", "bob", "frank", "heidi", "ivan"]),
			group("❤️", ["erin"])
		]),
		sampleComments.heidi,
		withReactions(sampleComments.bob, [group("🎉", ["alice", "charlie"])]),
		withReactions(pinned, [group("👀", ["charlie"])]),
		withReactions(sampleComments.ivan, [group("👍", ["grace", "judy"])]),
		sampleComments.mine,
		withReactions(sampleComments.judy, [group("🚀", ["alice", "bob", "erin"])])
	];

	const crowded = [
		withReactions(sampleComments.grace, [
			group("👍", ["alice", "bob", "charlie", "erin", "frank", "heidi", "ivan", "judy"]),
			group("👎", ["mallory"]),
			group("😆", ["bob", "erin"]),
			group("🎉", ["alice", "frank", "ivan"]),
			group("🫤", ["oscar"]),
			group("❤️", ["erin", "judy"]),
			group("🚀", ["alice", "charlie", "heidi", "peggy"]),
			group("👀", ["trent", "victor"])
		]),
		sampleComments.judy
	];

	const respond = (pathname: string, init: RequestInit) => {
		if (pathname.includes("com.atproto.repo.putRecord")) {
			const { collection, rkey } = JSON.parse(String(init.body));
			return Response.json({
				uri: `at://did:plc:alice/${collection}/${rkey}`,
				cid: pinned.cid
			});
		}
		return Response.json({});
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiscussion",
		component: PullDiscussion,
		tags: ["autodocs"],
		render: frame,
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			markup: sampleMarkup,
			currentVersion: 1,
			versions,
			versionHref: (version: number) =>
				`/tangled.org/core/pulls/1/${version}` as ResolvedPathname,
			comments,
			filter: { selected: commits, hideGeneral: false, showOtherCommits: false },
			onUpdateComment: async () => {}
		}
	});
</script>

{#snippet frame(args: Props)}
	<div class="w-160 bg-background-default">
		<PullDiscussion {...args} />
	</div>
{/snippet}

<!-- comments before v0 render with no version header, each version's own
     comments follow under a "v<n>" header, and only the latest version's are
     marked active -->
<Story name="Grouped by version" />

<Story name="No comments" args={{ comments: [] }} />

<!-- leaving commits[0] out of the selection drops the comment pinned to it -->
<Story
	name="Filtered out a commit's comments"
	args={{ filter: { selected: commits.slice(1), hideGeneral: false, showOtherCommits: false } }}
/>

<Story
	name="With pipeline status per version"
	args={{
		pipelineStatuses: pipelinesByCommitHash(versions.map((version) => version.head))
	}}
/>

<Story name="With reactions" args={{ comments: reacted }} parameters={{ auth: false }} />

<Story name="Signed in, reacting" args={{ comments: reacted }} parameters={{ auth: { respond } }} />

<Story
	name="Crowded reactions in a narrow panel"
	args={{ comments: crowded }}
	parameters={{ auth: { respond } }}
>
	{#snippet template(args)}
		<div class="w-100 bg-background-default">
			<PullDiscussion {...args} />
		</div>
	{/snippet}
</Story>

<Story
	name="Signed in, reactions fail to save"
	args={{ comments: reacted }}
	parameters={{ auth: true }}
/>

<Story
	name="New comment arrives"
	play={({ canvasElement }) =>
		expectSmoothArrival(canvasElement, {
			button: "Add comment",
			item: '[data-testid="roundGroup"] > div',
			edge: "discussionComment"
		})}
>
	{#snippet template(args)}
		<PullDiscussionArrivalFixture
			{...args}
			onDeleteComment={async () => {}}
			create={freshComment}
		/>
	{/snippet}
</Story>

<Story
	name="Pull request events"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole("link", { name: "View v0" })).toHaveAttribute(
			"href",
			"/tangled.org/core/pulls/1/0"
		);
		const selected = within(
			canvas.getByText("v1").closest('[data-testid="roundGroup"]')! as HTMLElement
		);
		await expect(selected.getByText("web", { exact: true })).toBeVisible();
		await expect(selected.getByText(/merged this pull request/)).toBeVisible();
	}}
	args={{
		comments: [
			{
				...sampleComments.bob,
				createdAt: "2024-10-03T12:00:00Z",
				body: "Could we also cover empty repositories here?"
			}
		],
		events: [
			{
				kind: "labeled",
				id: "labels",
				actor: { did: "did:plc:mara", handle: "mara.dev" },
				added: ["bug", "web"],
				removed: [],
				createdAt: "2024-10-04T14:00:00Z"
			},
			{
				kind: "assigned",
				id: "assignment",
				actor: { did: "did:plc:mara", handle: "mara.dev" },
				assignee: { did: "did:plc:ayush", handle: "naikaayush.com" },
				createdAt: "2024-10-04T14:30:00Z"
			},
			{
				kind: "completed",
				id: "merge",
				actor: { did: "did:plc:mara", handle: "mara.dev" },
				createdAt: "2024-10-04T15:00:00Z"
			}
		],
		pipelineStatuses: pipelinesByCommitHash(versions.map((version) => version.head))
	}}
>
	{#snippet template(args)}
		<div data-testid="event-preview" class="w-140 max-w-full bg-background-default">
			<PullDiscussion {...args} />
		</div>
	{/snippet}
</Story>
