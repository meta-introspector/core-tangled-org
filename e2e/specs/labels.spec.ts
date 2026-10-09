import { expect } from "@playwright/test";

import { editCob, knotRecordFor } from "../harness/api";
import {
	bobbin,
	button,
	confirmDelete,
	type Ctx,
	editLabels,
	field,
	flow,
	hydrant,
	knot,
	labelDefinitionId,
	labelOption,
	link,
	newLabel,
	not,
	page,
	placeholder,
	record,
	target,
	text,
	through,
	ticketId,
	triage,
	triageChip,
	triageToken,
	unique,
	where,
	within
} from "../harness/flow";
import { defineLabel, labelOff, labelOn, labelsOnKnot } from "../harness/shared";

const other = record("org.tangled.track.ticket");

const labelled = unique("labelled one");
const plain = unique("plain one");

// the sidebar can't make a label for a new repo's owner, so write it through the api
const labelTicket = async (ctx: Ctx) => {
	await defineLabel(triage)(ctx);
	const put = await editCob(ctx.actor, ctx.get(ticketId).uri, "label", (stored) => ({
		...stored,
		tangledLabels: [triageToken]
	}));
	expect(put.status, `labelling the ticket answered ${JSON.stringify(put.body)}`).toBe(200);
	await bobbin.indexed({ uri: put.body.uri, cid: put.body.cid });
};

const labelList = where(
	"the issues list for one label",
	(ctx) => `${ctx.repo.path}/issues?label=${triage}`
);

flow("a label chip opens the issue list filtered to that label")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: labelled })
	.ticket(other, { title: plain })
	.step("label the first ticket", labelTicket)

	.open(page.issue(ticketId))
	.sees(link(triage))
	.click(link(triage))
	.at(labelList)
	.sees(link(labelled))
	.sees(not(link(plain)));

flow("the repo owner can make a label from the issue sidebar")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: labelled })

	.open(page.issue(ticketId))
	.click(button("Edit labels"))
	.fill(placeholder("Filter labels…"), triage)
	.sees(
		target(`option Create "${triage}"`, (tab) => tab.getByRole("option", { name: /Create/ }))
	);

flow("a label made with spaces and a chosen colour is stored under its slug")
	.actor("owner")
	.repo()

	.open(newLabel)
	.fill(field("Name"), "Good First Issue")
	.click(button("Use colour #3b82f6"))
	.click(button("Add"))
	.sends(
		labelDefinitionId,
		knot,
		(ctx) => ({
			repo: ctx.repo.did,
			rkey: "good-first-issue",
			record: { $type: labelDefinitionId.nsid, name: "Good First Issue", color: "#3b82f6" }
		}),
		"create"
	)
	.trace(labelDefinitionId, through(knot, hydrant, bobbin))
	.at(page.settings)
	.sees(button("Delete Good First Issue"))
	.reload()
	.sees(button("Delete Good First Issue"));

flow("putting a label on an issue and taking it off")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "label me" })
	.step("define the label", defineLabel(triage))

	.open(page.issue(ticketId))
	.use(labelOn(ticketId, "ticket"))
	.use(labelOff(ticketId, "ticket"));

const settings = where("the repo's settings", (ctx) => `${ctx.repo.path}/settings`);
const deleteLabel = button(`Delete ${triage}`);

flow("deleting a label definition takes it off the issue")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "labelled, then not" })

	.open(newLabel)
	.fill(field("Name"), triage)
	.click(button("Add"))
	.sends(
		labelDefinitionId,
		knot,
		(ctx) => ({
			repo: ctx.repo.did,
			rkey: triage,
			record: { $type: labelDefinitionId.nsid, name: triage }
		}),
		"create"
	)
	.trace(labelDefinitionId, through(knot, hydrant, bobbin))
	.at(settings)
	.sees(deleteLabel)

	.open(page.issue(ticketId))
	.click(editLabels)
	.click(labelOption)
	.trace(ticketId, through(knot, hydrant, bobbin))
	.sees(triageChip)
	.step("the knot's ticket carries the label", async (ctx) =>
		expect(await labelsOnKnot(ctx, ticketId)).toEqual([triage])
	)

	.open(settings)
	.click(deleteLabel)
	.click(confirmDelete)
	.sends(
		labelDefinitionId,
		knot,
		(ctx) => ({ repo: ctx.repo.did, collection: labelDefinitionId.nsid, rkey: triage }),
		"delete"
	)
	.trace(labelDefinitionId, through(knot, hydrant, bobbin))
	.sees(not(deleteLabel))
	.open(page.issue(ticketId))
	.sees(text("labelled, then not"))
	.sees(not(triageChip))
	.step("the knot's ticket is off the label", async (ctx) =>
		expect(await labelsOnKnot(ctx, ticketId)).toEqual([])
	);

const taken = target("the refusal in the form", (tab) =>
	tab.getByRole("alert").filter({ hasText: "a label def already stands at" })
);

flow("a label name the repo already has is refused by the form")
	.actor("owner")
	.repo()
	.step("define the label", defineLabel(triage))

	.open(newLabel)
	.fill(field("Name"), triage)
	.click(button("Add"))
	.refused(labelDefinitionId, 409)
	.sees(taken)
	.at(newLabel);

flow("cancelling a new label writes nothing")
	.actor("owner")
	.repo()

	.open(newLabel)
	.fill(field("Name"), triage)
	.click(link("Cancel"))
	.at(settings)
	.sendsNothing(labelDefinitionId)
	.sees(text("No labels added yet"))
	.reload()
	.sees(text("No labels added yet"));

flow("cancelling a label delete keeps the label")
	.actor("owner")
	.repo()
	.step("define the label", defineLabel(triage))

	.open(settings)
	.click(deleteLabel)
	.click(
		within(
			target("the dialog", (tab) => tab.getByRole("dialog")),
			button("Cancel")
		)
	)
	.sendsNothing(labelDefinitionId)
	.sees(deleteLabel)
	.reload()
	.sees(deleteLabel)
	.step("the knot still has the label", async (ctx) => {
		const stored = await knotRecordFor(
			`at://${ctx.repo.did}/${labelDefinitionId.nsid}/${triage}`,
			"read"
		);
		expect(stored.value.name).toBe(triage);
	});
