import { expect } from "@playwright/test";

import { comments } from "../harness/api";
import {
	attestationId,
	bobbin,
	button,
	commentId,
	commentMenu,
	discussion,
	field,
	flow,
	hydrant,
	knot,
	menuItem,
	not,
	page,
	pds,
	placeholder,
	record,
	replacing,
	subscriptionId,
	target,
	text,
	through,
	ticketId
} from "../harness/flow";
import { retry429 } from "../harness/net";
import {
	commented,
	deletesComment,
	made,
	note,
	onCommentedIssue,
	stillStored
} from "../harness/shared";

const busy = 101;
const saying = (at: number) => `comment ${String(at).padStart(3, "0")}`;
const exactly = (words: string) =>
	target(`the comment saying ${words}`, (tab) => tab.getByText(words, { exact: true }));

flow("more than a hundred comments still show the newest one")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "a busy thread" })
	.step(`${busy} comments`, async (ctx) => {
		const write = async (at: number) => {
			// a burst this big outlasts the usual back off, so it waits longer and tries more often
			const reply = await retry429(
				() => comments.add(ctx.actor, ctx.repo.did, ctx.get(ticketId), saying(at)),
				10,
				1_000
			);
			const written = made(`comment ${at}`, reply);
			ctx.adopt(commentId, written);
			return written;
		};
		for (let from = 1; from < busy; from += 4) {
			const burst = Array.from({ length: Math.min(4, busy - from) }, (_, at) => from + at);
			await Promise.all(burst.map(write));
		}
		await bobbin.indexed(await write(busy));
	})

	.open(page.issue(ticketId))
	.sees(exactly(saying(1)))
	.sees(exactly(saying(busy)));

const reply = record("org.tangled.feed.comment");
const reaction = record("org.tangled.feed.reaction");

const replyBox = placeholder("Leave a reply...");

const threadTitle = "needs a thread";
const parentText = "the parent says this";
const replyText = "and the reply says that";
const editedParent = "the parent, but better";

const issuePicker = target("the issue's react button", (tab) =>
	tab.getByRole("button", { name: "React", exact: true }).first()
);
const commentPicker = target("the comment's react button", (tab) =>
	tab.getByRole("button", { name: "React", exact: true }).last()
);
const thumbs = button("React with 👍");
const chip = target("the 👍 chip", (tab) => tab.getByRole("button", { name: /^👍/ }));
const chipSaying = (count: number) =>
	target(`the 👍 chip saying ${count}`, (tab) =>
		tab.getByRole("button", { name: new RegExp(`^👍 ${count}$`) })
	);

// replies sit in the ml-2xl column under their parent, top level comments never do
const nested = (words: string) =>
	target(`${words} indented under its parent`, (tab) => tab.locator(".ml-2xl").getByText(words));

const withOneComment = (name: string) =>
	onCommentedIssue(name, {
		title: threadTitle,
		words: parentText,
		// a reply looks the subscription up in bobbin, and writes a second one if it's missing
		subscription: through(pds, hydrant, bobbin)
	});

withOneComment("replying under a comment nests it and survives a reload")
	.sees(not(nested(parentText)))
	.fill(replyBox, replyText)
	.click(button("Reply"))
	.sends(
		reply,
		knot,
		(ctx) => ({
			record: {
				subject: { uri: ctx.get(ticketId).uri },
				replyTo: { uri: ctx.get(commentId).uri, cid: ctx.get(commentId).cid },
				body: { text: replyText }
			}
		}),
		"create"
	)
	.trace(reply, through(knot, hydrant, bobbin))
	.sees(nested(replyText))
	.reload()
	.sees(text(parentText))
	.sees(nested(replyText))
	.sees(not(nested(parentText)))
	.step("the knot's copy of the reply names the parent", async (ctx) => {
		const stored = await knot.has(ctx.get(reply));
		if (stored.replyTo?.uri !== ctx.get(commentId).uri)
			throw new Error(`the reply says it answers ${stored.replyTo?.uri}`);
	});

flow("reacting to an issue and taking the reaction back")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "react to me" })

	.open(page.issue(ticketId))
	.click(issuePicker)
	.click(thumbs)
	.sends(
		reaction,
		knot,
		(ctx) => ({
			record: { reaction: "👍", subject: { uri: ctx.get(ticketId).uri } }
		}),
		"create"
	)
	.sees(not(chip))
	.trace(reaction, through(knot, hydrant, bobbin))
	.trace(attestationId, through(pds))
	.sees(chipSaying(1))
	.reload()
	.sees(chipSaying(1))

	.click(chip)
	.sends(reaction, knot, replacing(reaction), "delete")
	.sees(chipSaying(1))
	.trace(reaction, through(knot, hydrant, bobbin))
	.sees(not(chip))
	.reload()
	.sees(not(chip));

flow("a reaction from each of two people adds up and one taking theirs back leaves the other")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "react to me twice" })

	.open(page.issue(ticketId))
	.click(issuePicker)
	.click(thumbs)
	.trace(reaction, through(knot, hydrant, bobbin))
	.trace(attestationId, through(pds))
	.sees(chipSaying(1))

	.actor("fan")
	.open(page.issue(ticketId))
	.sees(chipSaying(1))
	.click(chip)
	.sends(reaction, knot, { record: { reaction: "👍" } }, "create")
	.trace(reaction, through(knot, hydrant, bobbin))
	.trace(attestationId, through(pds))
	.sees(chipSaying(2))
	.reload()
	.sees(chipSaying(2))
	.click(chip)
	.sends(reaction, knot, replacing(reaction), "delete")
	.trace(reaction, through(knot, hydrant, bobbin))
	.sees(chipSaying(1))
	.reload()
	.sees(chipSaying(1))

	.actor("owner")
	.open(page.issue(ticketId))
	.sees(chipSaying(1));

withOneComment("reacting to a comment and taking the reaction back")
	.click(commentPicker)
	.click(thumbs)
	.sends(
		reaction,
		knot,
		(ctx) => ({
			record: {
				reaction: "👍",
				subject: { uri: ctx.get(commentId).uri, cid: ctx.get(commentId).cid }
			}
		}),
		"create"
	)
	.trace(reaction, through(knot, hydrant, bobbin))
	.trace(attestationId, through(pds))
	.sees(chipSaying(1))
	.reload()
	.sees(chipSaying(1))

	.click(chip)
	.sends(reaction, knot, replacing(reaction), "delete")
	.trace(reaction, through(knot, hydrant, bobbin))
	.sees(not(chip))
	.reload()
	.sees(not(chip))
	.sees(text(parentText));

withOneComment("deleting a comment that has replies keeps the replies under a tombstone")
	.fill(replyBox, replyText)
	.click(button("Reply"))
	.trace(reply, through(knot, hydrant, bobbin))
	.sees(nested(replyText))

	.use(deletesComment)
	.sees(text("This comment was deleted."))
	.sees(not(text(parentText)))
	.sees(text(replyText))
	.reload()
	.sees(text("This comment was deleted."))
	.sees(not(text(parentText)))
	.sees(nested(replyText))
	.step("the reply is still on the knot", async (ctx) => {
		await knot.has(ctx.get(reply));
	});

// scoped to the edited card, so a chip elsewhere can't stand in for it
const chipOnEdited = target("the 👍 chip on the edited comment", (tab) =>
	tab
		.locator("div.group")
		.filter({ hasText: editedParent })
		.getByRole("button", { name: /^👍 1$/ })
);

withOneComment("editing a comment keeps its reactions on screen")
	.click(commentPicker)
	.click(thumbs)
	.trace(reaction, through(knot, hydrant, bobbin))
	.trace(attestationId, through(pds))
	.sees(chipSaying(1))

	.click(commentMenu)
	.click(menuItem("Edit comment"))
	.fill(placeholder("Edit your comment. Markdown is supported."), editedParent)
	.click(button("Save"))
	.sends(
		commentId,
		knot,
		replacing(commentId, (ctx) => ({
			subject: { uri: ctx.get(ticketId).uri },
			body: { text: editedParent }
		})),
		"put"
	)
	.trace(commentId, through(knot, hydrant, bobbin))
	.sees(text(editedParent))
	// before the reload, which would hide it
	.sees(chipOnEdited)
	.reload()
	.sees(text(editedParent))
	.sees(chipOnEdited);

const title = "the build is broken";

const edited = "same here, again";

flow("commenting on an issue you opened")
	.actor("owner")
	.repo()

	.open(page.newIssue)
	.fill(field("Title"), title)
	.click(button("Create issue"))
	.trace(ticketId, through(knot, hydrant, bobbin))
	// opening subscribed the author, so the comment must not subscribe again
	.trace(subscriptionId, through(pds, hydrant, bobbin))

	.open(page.issue(ticketId))
	.sees(button("Unsubscribe"))
	.fill(discussion, note)
	.click(button("Comment"))
	.trace(commentId, through(knot, hydrant, bobbin))
	.sees(text(note))
	.reload()
	.sees(text(note))
	.sees(button("Unsubscribe"));

flow("commenting on an issue")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: commented })

	.open(page.issue(ticketId))
	.fill(discussion, note)
	.click(button("Comment"))
	// the knot only takes a comment that names the version of the ticket it saw
	.sends(
		commentId,
		knot,
		(ctx) => ({
			record: { subject: { $type: "com.atproto.repo.strongRef", ...ctx.get(ticketId) } }
		}),
		"create"
	)
	.sees(text(commented))
	.sees(not(text(note)))
	.trace(commentId, through(knot, hydrant, bobbin))
	.sees(text(note))
	.trace(subscriptionId, through(pds))
	.reload()
	.sees(text(note));

onCommentedIssue("editing a comment")
	.click(commentMenu)
	.click(menuItem("Edit comment"))
	.fill(placeholder("Edit your comment. Markdown is supported."), edited)
	.click(button("Save"))
	.sends(
		commentId,
		knot,
		// the knot wants an edit to resend the subject too
		replacing(commentId, (ctx) => ({
			subject: { uri: ctx.get(ticketId).uri },
			body: { text: edited }
		})),
		"put"
	)
	.trace(commentId, through(knot, hydrant, bobbin))
	.sees(text(edited))
	.reload()
	.sees(text(edited));

onCommentedIssue("deleting a comment")
	.use(deletesComment)
	.sees(text(commented))
	.sees(not(text(note)))
	.reload()
	.sees(text(commented))
	.sees(not(text(note)));

const draft = "typed and never sent";

const editBox = placeholder("Edit your comment. Markdown is supported.");
const cancel = button("Cancel");

onCommentedIssue("cancelling a comment edit leaves the comment as it was")
	.click(commentMenu)
	.click(menuItem("Edit comment"))
	.fill(editBox, edited)
	.click(cancel)
	.sendsNothing(commentId)
	.sees(text(note))
	.sees(not(text(edited)))
	.reload()
	.sees(text(note))
	.sees(not(text(edited)))
	.step(
		"the knot and hydrant still have the first version",
		stillStored(commentId, (value) => value.body.text, note)
	);

onCommentedIssue("a comment typed and never sent is not written")
	.fill(discussion, draft)
	.open(page.issues)
	.sendsNothing(commentId)
	.open(page.issue(ticketId))
	.sees(not(text(draft)))
	.step("the box starts empty", async (ctx) => {
		await expect(discussion.locate(ctx.page, ctx)).toHaveValue("");
	});
