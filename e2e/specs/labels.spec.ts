import { expect } from "@playwright/test";

import { editCob, knotRecordFor } from "../harness/api";
import {
	bobbin,
	confirmDelete,
	createOption,
	type Ctx,
	editLabels,
	flow,
	hydrant,
	knot,
	labelDefinitionId,
	labelOption,
	link,
	newLabel,
	not,
	page,
	record,
	refusal,
	testid,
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
	(ctx) => `${ctx.repo.path}/issues?q=${encodeURIComponent(`is:open label:${triage}`)}`
);

flow("a label chip opens the issue list filtered to that label")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: labelled })
	.ticket(other, { title: plain })
	.step("label the first ticket", labelTicket)

	.open(page.issue(ticketId))
	.sees(triageChip)
	.click(triageChip)
	.at(labelList)
	.sees(link(labelled))
	.sees(not(link(plain)));

flow("the repo owner can make a label from the issue sidebar")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: labelled })

	.open(page.issue(ticketId))
	.click(editLabels)
	.fill(testid("search"), triage)
	.sees(createOption);

flow("a label made with spaces and a chosen colour is stored under its slug")
	.actor("owner")
	.repo()

	.open(newLabel)
	.fill(testid("name"), "Good First Issue")
	.click(testid("setColor", { value: "#3b82f6" }))
	.click(testid("create"))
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
	.sees(testid("confirmLabelDelete", { name: "Good First Issue" }))
	.reload()
	.sees(testid("confirmLabelDelete", { name: "Good First Issue" }));

flow("putting a label on an issue and taking it off")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "label me" })
	.step("define the label", defineLabel(triage))

	.open(page.issue(ticketId))
	.use(labelOn(ticketId, "ticket"))
	.use(labelOff(ticketId, "ticket"));

const settings = where("the repo's settings", (ctx) => `${ctx.repo.path}/settings`);
const deleteLabel = testid("confirmLabelDelete", { name: triage });

flow("deleting a label definition takes it off the issue")
	.fixme("hard delete is deferred in the knot")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "labelled, then not" })

	.open(newLabel)
	.fill(testid("name"), triage)
	.click(testid("create"))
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

flow("a label name the repo already has is refused by the form")
	.actor("owner")
	.repo()
	.step("define the label", defineLabel(triage))

	.open(newLabel)
	.fill(testid("name"), triage)
	.click(testid("create"))
	.refused(labelDefinitionId, 409)
	.sees(refusal)
	.at(newLabel);

flow("cancelling a new label writes nothing")
	.actor("owner")
	.repo()

	.open(newLabel)
	.fill(testid("name"), triage)
	.click(testid("back"))
	.at(settings)
	.sendsNothing(labelDefinitionId)
	.sees(testid("settingsEmpty"))
	.reload()
	.sees(testid("settingsEmpty"));

flow("cancelling a label delete keeps the label")
	.actor("owner")
	.repo()
	.step("define the label", defineLabel(triage))

	.open(settings)
	.click(deleteLabel)
	.click(within(testid("labelDelete"), testid("close")))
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
