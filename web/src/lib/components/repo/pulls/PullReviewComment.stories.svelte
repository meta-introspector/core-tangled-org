<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReviewComment from "#lib/components/repo/pulls/PullReviewComment.svelte";
	import { sampleComments, sampleMarkup } from "#fixtures/comments.ts";
	import type { CommentView } from "#lib/components/comment/comments.ts";

	const { erin, grace } = sampleComments;

	// a comment pinned to one commit of a version: the header shows `user @ <change> <time>`
	const pinned: CommentView = {
		...erin,
		embed: {
			repo: "did:plc:igzuueb63dytyy3tpaweofuu",
			commit: "e7c3cb9af7ffe49c6bbefdba277245ddec4ed69a",
			change: "mrsrmsqllrmrwnspkqmutuynsvvswnmn"
		} as CommentView["embed"]
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullReviewComment",
		component: ReviewComment,
		tags: ["autodocs"],
		args: {
			comment: erin,
			active: false,
			markup: sampleMarkup,
			onedit: async () => {},
			ondelete: async () => {}
		}
	});
</script>

<Story name="Comment">
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Active Comment" args={{ comment: grace, active: true }}>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Pinned to a commit" args={{ comment: pinned, active: true }}>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>

<!-- a narrow panel is where the header has to wrap: username, then `@ <change>`, then the time -->
<Story name="Narrow panel wraps the header" args={{ comment: pinned, active: true }}>
	{#snippet template(args)}
		<div class="w-52 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>
