<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReviewComment from "#lib/components/repo/pulls/PullReviewComment.svelte";
	import { sampleComments, sampleMarkup } from "#fixtures/comments.ts";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import type { CommentView } from "#lib/components/comment/comments.ts";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";

	const { erin, grace } = sampleComments;

	const respond = (): Response =>
		Response.json({
			uri: "at://did:plc:alice/org.tangled.feed.reaction/3lknew",
			cid: erin.cid
		});

	const stale = { markup: sampleMarkup, onedit: async () => {}, ondelete: async () => {} };

	const thumbed = {
		...erin,
		reactions: [
			{
				kind: "👍" as const,
				count: 3,
				users: [
					{ did: "did:plc:bob", handle: "bob.tngl.sh" },
					{ did: "did:plc:charlie", handle: "charlie.tngl.sh" },
					{ did: "did:plc:david", handle: "david.tngl.sh" }
				],
				isReacted: false
			}
		] satisfies ReactionGroup[]
	};

	const chipCount = (canvas: ReturnType<typeof within>, kind: string, count: number) =>
		waitFor(() =>
			expect(canvas.getByRole("button", { name: new RegExp(`^${kind}`) })).toHaveAttribute(
				"data-count",
				String(count)
			)
		);

	const staleAfterChip = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(await canvas.findByRole("button", { name: /^👍/ }));
		await chipCount(canvas, "👍", 4);
		await userEvent.click(canvas.getByRole("button", { name: "Re-read" }));
		await chipCount(canvas, "👍", 4);
	};

	const staleAfterPicker = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(await canvas.findByRole("button", { name: "React" }));
		await userEvent.click(await canvas.findByRole("button", { name: "React with 🎉" }));
		await chipCount(canvas, "🎉", 1);
		await userEvent.click(canvas.getByRole("button", { name: "Re-read" }));
		await chipCount(canvas, "🎉", 1);
	};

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

<script lang="ts">
	let read = $state(thumbed);
	let readBare = $state(erin);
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

<!-- the parent hands back what bobbin had before the write landed -->
<Story
	name="A stale re-read keeps a chip reaction"
	parameters={{ auth: { respond } }}
	play={staleAfterChip}
	asChild
>
	<ReviewComment comment={read} {...stale} />
	<button onclick={() => (read = { ...thumbed })}>Re-read</button>
</Story>

<Story
	name="A stale re-read keeps a picker reaction"
	parameters={{ auth: { respond } }}
	play={staleAfterPicker}
	asChild
>
	<ReviewComment comment={readBare} {...stale} />
	<button onclick={() => (readBare = { ...erin })}>Re-read</button>
</Story>
