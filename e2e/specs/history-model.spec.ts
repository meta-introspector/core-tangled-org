import { expect, test } from "@playwright/test";

import { knotReadAs } from "../harness/api";
import { config } from "../harness/config";
import { exactLink, flow, page, testid, text, ticketId, type Ctx, within } from "../harness/flow";
import { push } from "../harness/git";
import { bobbinLetsIn, ownsPrivateRepo } from "../harness/private";
import { recall, remember, addsCollaborator, removesCollaborator } from "../harness/shared";

const secret = "membership churns, the reading invariant doesn't\n";
const issue = "an issue that survives a roster change";
const ghost = `did:plc:${"mochi".padEnd(24, "a")}`;

const bob = (ctx: Ctx) => recall(ctx, "bob");

const knotHidesFromBob = async (ctx: Ctx) => {
	const hidden = await knotReadAs(bob(ctx), ctx.repo.did, "com.atproto.repo.listRecords", {
		repo: ctx.repo.did,
		collection: "org.tangled.repo.manifest"
	});
	const missing = await knotReadAs(bob(ctx), ghost, "com.atproto.repo.listRecords", {
		repo: ghost,
		collection: "org.tangled.repo.manifest"
	});
	expect([hidden.status, hidden.body?.error]).toEqual([missing.status, missing.body?.error]);
};

flow("a private repo's membership churn keeps every reader in the state the roster names")
	.step("leave room for four roster transitions", async () => {
		test.setTimeout(test.info().timeout + 120_000);
	})
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo",
		ownsPrivateRepo({ files: { "secret.txt": secret }, tag: "v1.0", issue })
	)
	.step("bob starts outside", async (ctx) => {
		await bobbinLetsIn(bob, false)(ctx);
		await knotHidesFromBob(ctx);
	})
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))
	.step("bob pushes a commit while he's on the roster", async (ctx) => {
		await push(bob(ctx), ctx.repo.did, { "bob-was-here.txt": "while the roster had me\n" });
	})
	.step("the push didn't move bob's access", bobbinLetsIn(bob, true))
	.use(removesCollaborator("bob"))
	.step("bobbin hides the repo from bob again, and the knot agrees", async (ctx) => {
		await bobbinLetsIn(bob, false)(ctx);
		await knotHidesFromBob(ctx);
	})
	.step("the owner pushes while bob is off the roster", async (ctx) => {
		await push(ctx.actor, ctx.repo.did, { "bob-left.txt": "gone from the roster\n" });
	})
	.step("the content kept moving but bob stayed out", bobbinLetsIn(bob, false))
	.use(addsCollaborator("bob"))
	.step("a re-add converges too", bobbinLetsIn(bob, true));

flow("the re-added collaborator reads the repo through the web like the owner does")
	.step("leave room for two roster transitions", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo",
		ownsPrivateRepo({ files: { "secret.txt": secret }, tag: "v1.0", issue })
	)
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))
	.use(removesCollaborator("bob"))
	.step("bobbin hides the repo from bob", bobbinLetsIn(bob, false))
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo again", bobbinLetsIn(bob, true))
	.actor("bob")
	.open(page.repo)
	.sees(exactLink("secret.txt"))
	.open(page.issue(ticketId))
	.sees(within(testid("ticketTitle"), text(issue)));
