<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import Comment from "#lib/components/comment/Comment.svelte";
	import { sampleComments } from "#fixtures/comments.ts";

	const { erin, grace } = sampleComments;

	const { Story } = defineMeta({
		title: "Comment/Comment",
		component: Comment,
		tags: ["autodocs"],
		argTypes: {
			variant: { control: "inline-radio", options: ["top", "reply"] }
		},
		args: {
			authorHandle: erin.authorHandle,
			authorDid: erin.authorDid,
			createdAt: erin.createdAt,
			body: erin.body,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			subjectUri: erin.uri,
			variant: "top",
			target: PDS
		}
	});
</script>

<Story name="Top level" />
<Story
	name="Reply"
	args={{
		variant: "reply",
		authorHandle: grace.authorHandle,
		authorDid: grace.authorDid,
		createdAt: grace.createdAt,
		body: grace.body,
		subjectUri: grace.uri
	}}
/>
<Story
	name="Task list"
	args={{ body: "- [x] ship the fix\n- [ ] write the story" }}
	play={async ({ canvasElement }) => {
		const label = await waitFor(() => within(canvasElement).getByText("ship the fix"));
		await expect(getComputedStyle(label).cursor).toBe("text");
	}}
/>
