<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import MessageSquarePlus from "$icon/message-square-plus";
	import Pencil from "$icon/pencil";
	import CommentEditor from "./CommentEditor.svelte";
	import MockAuthProvider, {
		mockAccounts
	} from "$lib/components/testing/MockAuthProvider.svelte";
	import {
		sampleComments,
		sampleMarkup,
		sampleSubjectCid,
		sampleSubjectUri
	} from "./sampleComments";

	const { mine } = sampleComments;

	// edit-mode args reused by the Editing and Failed edit stories
	const editArgs = {
		rkey: mine.rkey,
		createdAt: mine.createdAt,
		body: mine.body,
		placeholder: "Edit your comment. Markdown is supported.",
		submitLabel: "Save",
		submitIcon: Pencil,
		oncancel: () => undefined
	};

	const storyAccounts = mockAccounts.slice(0, 2);

	const { Story } = defineMeta({
		title: "Comment/CommentEditor",
		component: CommentEditor,
		tags: ["autodocs"],
		args: {
			subjectUri: sampleSubjectUri,
			subjectCid: sampleSubjectCid,
			authorDid: mine.authorDid,
			authorHandle: mine.authorHandle,
			markup: sampleMarkup,
			rows: 4,
			placeholder: "Add to the discussion. Markdown is supported.",
			submitLabel: "Comment",
			submitIcon: MessageSquarePlus
		}
	});
</script>

<!-- composing a new comment: empty, "Comment" label, no cancel -->
<Story name="Compose" />

<!-- editing an existing comment: prefilled body, "Save" label, cancel available -->
<Story name="Editing" args={editArgs} />

<!-- editing then failing to save against a fake agent that rejects -->
<Story
	name="Failed edit"
	args={editArgs}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
	}}
>
	{#snippet template(args)}
		<MockAuthProvider>
			<CommentEditor {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story
	name="Composing with several accounts"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /comment as bob/i })).toBeVisible()
		);
	}}
>
	{#snippet template(args)}
		<MockAuthProvider accounts={storyAccounts}>
			<CommentEditor {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story
	name="Editing with several accounts"
	args={editArgs}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByRole("button", { name: /comment as/i })).toBeNull();
		await waitFor(() => expect(canvas.getByRole("button", { name: "Save" })).toBeVisible());
	}}
>
	{#snippet template(args)}
		<MockAuthProvider accounts={storyAccounts}>
			<CommentEditor {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story
	name="Expired session for the picked account"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await userEvent.type(canvas.getByPlaceholderText(/add to the discussion/i), "as bob");
		await userEvent.click(canvas.getByRole("button", { name: "Comment" }));
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/session expired/i)
		);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /comment as alice/i })).toBeVisible()
		);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await waitFor(() => expect(canvas.getByRole("menuitem", { name: /carol/i })).toBeVisible());
		expect(canvas.queryByRole("menuitem", { name: /bob/i })).toBeNull();
	}}
>
	{#snippet template(args)}
		<MockAuthProvider accounts={mockAccounts} expired={["did:plc:bob"]}>
			<CommentEditor {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>
