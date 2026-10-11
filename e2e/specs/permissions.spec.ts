import { knotReply, ticketRecord, tickets } from "../harness/api";
import { seeded } from "../harness/config";
import {
	bobbin,
	component,
	type Ctx,
	flow,
	hydrant,
	knot,
	link,
	loginThen,
	moreActions,
	not,
	page,
	pds,
	refusedByPolicy,
	refusedTicketId,
	subscriptionId,
	testid,
	text,
	through,
	ticketId,
	within
} from "../harness/flow";
import { stamp } from "../harness/net";
import { deletesIssue, forgetTheLogin } from "../harness/shared";

const policyIs = (policy: string) => `where contribution policy is ${policy}`;
const shownByButton = (policy: string) =>
	within(testid("stateChangeError"), text(policyIs(policy)));

const title = "the build is broken";
const fixedTitle = "a typo in the title";

flow("an outsider keeps erase but loses edit and close when the policy tightens")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.open(page.newIssue)
	.fill(testid("title"), title)
	.click(testid("submit"))
	.trace(ticketId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))

	.actor("owner")
	.policy("collaborators")

	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.click(testid("requestStateChange"))
	.refused(refusedTicketId, 403)
	.sees(shownByButton("collaborators"))
	.knotStored(ticketId, "open")
	.click(moreActions)
	.click(testid("setEditing"))
	.fill(testid("title"), fixedTitle)
	.click(within(component("TicketForm"), testid("submit")))
	.refused(refusedTicketId, 403)
	.sees(refusedByPolicy("collaborators"))
	.knotStored(ticketId, "open")
	.click(testid("cancel"))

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
	.sees(not(testid("requestStateChange")));

flow("a members only repo takes a knot member's issue and refuses a stranger's")
	.actor("owner")
	.repo()
	.policy("members")

	.actor(seeded.bob)
	.open(page.newIssue)
	.fill(testid("title"), title)
	.click(testid("submit"))
	.trace(ticketId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))
	.at(page.issues)
	.sees(link(title))

	.actor(seeded.charlie)
	.open(page.newIssue)
	.fill(testid("title"), "let me in")
	.click(testid("submit"))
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
	.sees(not(testid("requestStateChange")))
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
	.sees(testid("requestStateChange"));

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
	.sees(testid("settingsSectionTitle", { name: "danger" }))
	.actor(seeded.charlie)
	.open(page.settings)
	.sees(
		within(
			testid("errorMessage"),
			text("You need push access to this repository to change its settings")
		)
	);

flow("a stranger can't create a repo on the closed knot and the form says why")
	.actor(seeded.charlie)
	.open(page.newRepo)
	.fill(testid("name"), () => `e2e-denied-${stamp()}`)
	.click(testid("submit"))
	.sees(within(testid("errorAlert"), text("only knot admin or member")));

flow("a stranger sees no close, edit or delete on someone else's issue")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title })
	.actor(seeded.charlie)
	.open(page.issue(ticketId))
	.sees(text(title))
	.sees(not(testid("requestStateChange")))
	.click(moreActions)
	.sees(testid("navigatorClipboardWriteText"))
	.sees(not(testid("setEditing")))
	.sees(not(testid("openDeleteConfirm")));
