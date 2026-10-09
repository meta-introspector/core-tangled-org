import { knotReply, ticketRecord, tickets } from "../harness/api";
import { seeded } from "../harness/config";
import {
	bobbin,
	button,
	type Ctx,
	field,
	flow,
	hydrant,
	knot,
	link,
	loginThen,
	menuItem,
	moreActions,
	not,
	page,
	pds,
	refusedByPolicy,
	refusedTicketId,
	subscriptionId,
	target,
	text,
	through,
	ticketId
} from "../harness/flow";
import { stamp } from "../harness/net";
import { deletesIssue, forgetTheLogin } from "../harness/shared";

const policyIs = (policy: string) => `where contribution policy is ${policy}`;
const shownByButton = (policy: string) =>
	target("the refusal beside the button", (tab) =>
		tab.getByRole("status").filter({ hasText: policyIs(policy) })
	);

const title = "the build is broken";
const fixedTitle = "a typo in the title";

flow("an outsider keeps erase but loses edit and close when the policy tightens")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.open(page.newIssue)
	.fill(field("Title"), title)
	.click(button("Create issue"))
	.trace(ticketId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))

	.actor("owner")
	.policy("collaborators")

	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.click(button("Close issue"))
	.refused(refusedTicketId, 403)
	.sees(shownByButton("collaborators"))
	.knotStored(ticketId, "open")
	.click(moreActions)
	.click(menuItem("Edit"))
	.fill(field("Title"), fixedTitle)
	.click(button("Save"))
	.refused(refusedTicketId, 403)
	.sees(refusedByPolicy("collaborators"))
	.knotStored(ticketId, "open")
	.click(button("Cancel"))

	.use(deletesIssue)
	.at(page.issues)
	.sees(not(link(title)));

flow(
	"the issue page stops offering close and edit to an author the policy no longer lets change it"
)
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.ticket(ticketId, { title })
	.actor("owner")
	.policy("collaborators")
	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.sees(not(button("Close issue")));

flow("a members only repo takes a knot member's issue and refuses a stranger's")
	.actor("owner")
	.repo()
	.policy("members")

	.actor(seeded.bob)
	.open(page.newIssue)
	.fill(field("Title"), title)
	.click(button("Create issue"))
	.trace(ticketId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))
	.at(page.issues)
	.sees(link(title))

	.actor(seeded.charlie)
	.open(page.newIssue)
	.fill(field("Title"), "let me in")
	.click(button("Create issue"))
	.refused(refusedTicketId, 403)
	.sees(refusedByPolicy("members"))
	.at(page.newIssue)
	.open(page.issues)
	.sees(link(title))
	.sees(not(link("let me in")));

const alicesClose = (ctx: Ctx) => tickets.setState(ctx.actor, ctx.get(ticketId), "closed");

flow("a knot admin closes a stranger's issue through the api")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.ticket(ticketId, { title })

	.actor(seeded.alice)
	.open(page.issue(ticketId))
	.sees(text(title))
	.sees(not(button("Close issue")))
	.step("alice closes it through the api", alicesClose)
	.learn(ticketId)
	.follow(ticketId, through(knot, hydrant, bobbin))
	.knotStored(ticketId, "closed");

flow("a closed issue still has its author after a knot admin closes it")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.ticket(ticketId, { title })
	.actor(seeded.alice)
	.step("alice closes it through the api", alicesClose)
	.learn(ticketId)
	.follow(ticketId, through(knot, hydrant, bobbin))
	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.sees(button("Reopen issue"));

flow("a knot admin can close an issue on a collaborators only repo but not open one")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.ticket(ticketId, { title })
	.actor("owner")
	.policy("collaborators")

	.actor(seeded.alice)
	.rejects(
		"alice opening an issue",
		(ctx) =>
			knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.createRecord", {
				collection: ticketId.nsid,
				record: ticketRecord("let the admin in")
			}),
		403
	)
	.step("alice closes it through the api", alicesClose)
	.learn(ticketId)
	.follow(ticketId, through(knot, hydrant, bobbin))
	.knotStored(ticketId, "closed");

flow("a signed out visitor is sent to log in by the pages that need an account")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.open(page.repo)
	.step("signs out", forgetTheLogin)
	.open(page.newIssue)
	.at(loginThen((ctx) => `${ctx.repo.path}/issues/new`))
	.open(page.settings)
	.at(loginThen((ctx) => `${ctx.repo.path}/settings`))
	.open(page.newRepo)
	.at(loginThen(() => "/repo/new"));

flow("a stranger opening a repo's settings is told they need push access")
	.actor("owner")
	.repo()
	.open(page.settings)
	.sees(text("Danger zone"))
	.actor(seeded.charlie)
	.open(page.settings)
	.sees(text("You need push access to this repository to change its settings"));

flow("a stranger can't create a repo on the closed knot and the form says why")
	.actor(seeded.charlie)
	.open(page.newRepo)
	.fill(field("Repository name"), () => `e2e-denied-${stamp()}`)
	.click(button("Create repository"))
	.sees(text("only knot admin or member"));

flow("a stranger sees no close, edit or delete on someone else's issue")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title })
	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.sees(text(title))
	.sees(not(button("Close issue")))
	.click(moreActions)
	.sees(menuItem("Copy AT URI"))
	.sees(not(menuItem("Edit")))
	.sees(not(menuItem("Delete")));
