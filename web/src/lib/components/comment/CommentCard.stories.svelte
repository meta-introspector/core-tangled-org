<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import CommentCard from "#lib/components/comment/CommentCard.svelte";
	import {
		sampleComments,
		sampleMarkup,
		sampleSubjectCid,
		sampleSubjectUri,
		sampleThread,
		soloThread
	} from "#fixtures/comments.ts";
	import {
		reactionWrite,
		staleAfterChip,
		staleAfterPicker,
		thumbsUp
	} from "#fixtures/reactions.ts";
	import { moderationPage } from "#storybook/moderation.ts";
	import type { ModerationLevel, ModerationTarget } from "#lib/api/moderationLabels.ts";
	import type { CommentView } from "#lib/components/comment/comments.ts";

	// a thread the logged-in user owns, so the edit affordance shows
	const myThread = { self: sampleComments.mine, replies: [] };
	// an image renders far taller than its one line of source
	const myTallThread = {
		self: {
			...sampleComments.mine,
			body: `![screenshot](${location.origin}/og-image.png)\n\nLooks better now.`
		},
		replies: []
	};

	const moderated = (
		comment: CommentView,
		level: ModerationLevel,
		target: ModerationTarget
	): CommentView => ({ ...comment, moderation: { level, target } });

	const flaggedThread = {
		self: moderated(sampleComments.erin, "warn", "did:plc:erin"),
		replies: [sampleComments.frank, sampleComments.grace]
	};
	const flaggedSoloThread = {
		self: moderated(sampleComments.erin, "warn", "did:plc:erin"),
		replies: []
	};
	const hiddenThread = {
		self: moderated(sampleComments.erin, "hide", "did:plc:erin"),
		replies: [sampleComments.frank]
	};
	const flaggedReplyThread = {
		self: sampleComments.erin,
		replies: [moderated(sampleComments.frank, "warn", "did:plc:frank"), sampleComments.grace]
	};
	const flaggedCommentThread = {
		self: sampleComments.erin,
		replies: [
			moderated(
				sampleComments.frank,
				"warn",
				"at://did:plc:frank/org.tangled.feed.comment/frank"
			),
			sampleComments.grace
		]
	};
	const myFlaggedThread = {
		self: moderated(sampleComments.mine, "hide", "did:plc:alice"),
		replies: []
	};

	const thumbed = { ...sampleComments.erin, reactions: [thumbsUp] };

	const { Story } = defineMeta({
		title: "Comment/CommentCard",
		component: CommentCard,
		tags: ["autodocs"],
		args: {
			thread: soloThread,
			subjectUri: sampleSubjectUri,
			subjectCid: sampleSubjectCid,
			markup: sampleMarkup,
			target: PDS,
			privateRepo: false
		}
	});
</script>

<script lang="ts">
	let read = $state({ self: thumbed, replies: [] });
	let readBare = $state(soloThread);
</script>

<!-- logged out: the reply affordance is a login prompt -->
<Story name="Top level only" />
<Story name="With replies" args={{ thread: sampleThread }} />

<!-- logged in: the reply field is always there; its button only appears once there is text -->
<Story
	name="Replying"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const textarea = canvas.getByPlaceholderText("Leave a reply...");
		expect(canvas.queryByRole("button", { name: "Reply" })).toBeNull();
		expect(canvas.queryByRole("switch")).toBeNull();
		await userEvent.type(textarea, "first line{Shift>}{Enter}{/Shift}second line");
		await expect(canvas.getByRole("button", { name: "Reply" })).toBeInTheDocument();
		expect(canvas.queryByRole("button", { name: "Cancel" })).toBeNull();
		await userEvent.clear(textarea);
		await waitFor(() => expect(canvas.queryByRole("button", { name: "Reply" })).toBeNull());
	}}
/>

<!-- logged in as the author: the edit icon opens an inline editor prefilled with the body -->
<Story
	name="Editing"
	args={{ thread: myThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(
			canvas.getByRole("button", {
				name: /more actions for alice\.tngl\.sh's comment/i
			})
		);
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit comment" }));
		const textarea = await waitFor(() => canvas.getByPlaceholderText(/edit your comment/i));
		await expect(textarea).toHaveValue(sampleComments.mine.body);
		await expect(canvas.getByRole("button", { name: "Save" })).toBeInTheDocument();
		await expect(canvas.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
	}}
/>

<!-- the editor fills the height the rendered comment took, so the card doesn't jump -->
<Story
	name="Editing a tall comment"
	args={{ thread: myTallThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const card = canvas.getByTestId("commentCard");
		await waitFor(() =>
			expect(canvas.getByRole("img", { name: "screenshot" }).offsetHeight).toBeGreaterThan(
				100
			)
		);
		const resting = card.offsetHeight;
		await userEvent.click(
			canvas.getByRole("button", {
				name: /more actions for alice\.tngl\.sh's comment/i
			})
		);
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit comment" }));
		await waitFor(() => canvas.getByPlaceholderText(/edit your comment/i));
		await expect(card.offsetHeight).toBe(resting);
	}}
/>

<Story
	name="Reporting a reply"
	args={{ thread: sampleThread }}
	parameters={{ auth: true, ...moderationPage }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(
			canvas.getByRole("button", { name: /more actions for frank\.tngl\.sh's reply/i })
		);
		// the actions row fades in on real hover, which a synthetic pointer cannot do, so
		// assert the menu is in the tree rather than painted
		await expect(
			await canvas.findByRole("menuitem", { name: /report reply/i })
		).toBeInTheDocument();
		await expect(canvas.getByRole("menuitem", { name: /report user/i })).toBeInTheDocument();
		expect(canvas.queryByRole("button", { name: "Edit comment" })).toBeNull();

		await userEvent.click(
			canvas.getByRole("button", { name: /more actions for erin\.tngl\.sh's comment/i })
		);
		await expect(
			await canvas.findByRole("menuitem", { name: /report comment/i })
		).toBeInTheDocument();
	}}
/>

<Story
	name="Private comment without a knot"
	args={{ thread: sampleThread, privateRepo: true }}
	parameters={{ auth: true, ...moderationPage }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(
			canvas.getByRole("button", { name: /more actions for frank\.tngl\.sh's reply/i })
		);
		await expect(canvas.findByRole("menuitem", { name: "Copy AT URI" })).resolves.toBeDefined();
		expect(canvas.queryByRole("menuitem", { name: /report/i })).toBeNull();
	}}
/>

<Story
	name="Editing with several accounts"
	args={{ thread: myThread }}
	parameters={{ auth: { accounts: 2 } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(
			canvas.getByRole("button", {
				name: /more actions for alice\.tngl\.sh's comment/i
			})
		);
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit comment" }));
		await waitFor(() => canvas.getByPlaceholderText(/edit your comment/i));
		await expect(canvas.getByRole("button", { name: "Save" })).toBeInTheDocument();
		expect(canvas.queryByRole("button", { name: /comment as/i })).toBeNull();
	}}
/>

<Story
	name="Flagged author"
	args={{ thread: flaggedThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("This account has been flagged.")).toBeInTheDocument();
		expect(canvas.queryByText(/on the cusp/)).toBeNull();
		expect(canvas.queryByPlaceholderText("Leave a reply...")).toBeNull();
	}}
/>

<Story
	name="Flagged author without replies"
	args={{ thread: flaggedSoloThread }}
	parameters={{ auth: true }}
/>

<Story
	name="Flagged author revealed"
	args={{ thread: flaggedThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Show anyway" }));
		await expect(canvas.getByText(/on the cusp/)).toBeInTheDocument();
		await expect(canvas.getByPlaceholderText("Leave a reply...")).toBeInTheDocument();
	}}
/>

<Story
	name="Hidden author"
	args={{ thread: hiddenThread }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByText("This account has been hidden by moderators.")
		).toBeInTheDocument();
		expect(canvas.queryByRole("button", { name: "Show anyway" })).toBeNull();
		expect(canvas.queryByText(/to leave a reply/)).toBeNull();
	}}
/>

<Story name="Flagged reply" args={{ thread: flaggedReplyThread }} parameters={{ auth: true }} />

<Story
	name="Own hidden comment"
	args={{ thread: myFlaggedThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByText("This account has been hidden by moderators.")).toBeNull();
		await expect(canvas.getByPlaceholderText("Leave a reply...")).toBeInTheDocument();
	}}
/>

<Story
	name="Flagged comment"
	args={{ thread: flaggedCommentThread }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("This comment has been flagged.")).toBeInTheDocument();
	}}
/>

<!-- the parent hands back what bobbin had before the write landed -->
<Story
	name="A stale re-read keeps a chip reaction"
	parameters={{ auth: { respond: reactionWrite } }}
	play={staleAfterChip}
	asChild
>
	<CommentCard
		thread={read}
		subjectUri={sampleSubjectUri}
		subjectCid={sampleSubjectCid}
		markup={sampleMarkup}
		target={PDS}
		privateRepo={false}
	/>
	<button onclick={() => (read = { self: { ...thumbed }, replies: [] })}>Re-read</button>
</Story>

<Story
	name="A stale re-read keeps a picker reaction"
	parameters={{ auth: { respond: reactionWrite } }}
	play={staleAfterPicker}
	asChild
>
	<CommentCard
		thread={readBare}
		subjectUri={sampleSubjectUri}
		subjectCid={sampleSubjectCid}
		markup={sampleMarkup}
		target={PDS}
		privateRepo={false}
	/>
	<button onclick={() => (readBare = { ...soloThread, self: { ...soloThread.self } })}
		>Re-read</button
	>
</Story>
