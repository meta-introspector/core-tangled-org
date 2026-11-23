import { expect } from "@playwright/test";

import {
	comments,
	editCob,
	erase,
	knotRecord,
	knotRecords,
	knotReply,
	serviceDo,
	spindlePost,
	tickets
} from "../harness/api";
import { config, seeded } from "../harness/config";
import {
	type Ctx,
	bobbin,
	declarationId,
	hydrant,
	knot,
	replacing,
	through,
	flow,
	not,
	page,
	pullId,
	patchId,
	refusal,
	settingsAt,
	type Target,
	testid,
	ticketId
} from "../harness/flow";
import { get, partsOf, request, selfUri, stamp, until, xrpc } from "../harness/net";
import { spindle } from "../harness/services";
import { forgetTheLogin, manifestOf, workflow, workflowPath } from "../harness/shared";

// has to match KNOT_LEGACY_ADMIN_SECRET in svc/knot2
const mintInvite = async () => {
	const reply = await request(xrpc(config.knotUrl, "org.tangled.temp.server.createInviteCode"), {
		method: "POST",
		basic: "admin:super-strong-devonly-key",
		json: { useCount: 1 }
	});
	expect(reply.status, `the knot answered ${JSON.stringify(reply.body)}`).toBe(200);
	return reply.body.code as string;
};
const redeem = (who: Ctx["actor"], code: string) =>
	serviceDo(who, config.knotUrl, config.knotDid, "org.tangled.temp.server.redeemInviteCode", {
		json: { code }
	});
const memberRecord = (did: string) =>
	knotRecord(`at://${config.knotDid}/org.tangled.knot.member/${did}`);
const invites = new WeakMap<Ctx, string>();

flow("a knot invite that was already used can't make a second member")
	.actor("first")
	.step("the knot mints a one use invite", async (ctx) => {
		invites.set(ctx, await mintInvite());
	})
	.step("the first account redeems it", async (ctx) => {
		const reply = await redeem(ctx.actor, invites.get(ctx)!);
		expect(reply.status, `the knot answered ${JSON.stringify(reply.body)}`).toBe(200);
	})
	.actor("second")
	.rejects(
		"the second account redeeming the same code",
		(ctx) => redeem(ctx.actor, invites.get(ctx)!),
		400
	)
	.step("the knot has no member record for the second account", async (ctx) => {
		expect(await memberRecord(ctx.actor.did)).toBeUndefined();
	});

const CI = "org.tangled.ci";

flow(
	"asking spindle about a pipeline, branch or workflow the repo doesn't have is the caller's mistake"
)
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("spindle has a pipeline for the push", (ctx) =>
		spindle.hasPipeline(ctx.repo.did, ctx.pushed.sha, "push")
	)
	.rejects(
		"cancelling a pipeline that doesn't exist",
		(ctx) =>
			spindlePost(ctx.actor, `${CI}.cancelPipeline`, {
				repo: ctx.repo.did,
				pipeline: "nonexistent"
			}),
		404
	)
	.rejects(
		"listing the workflows of a branch that doesn't exist",
		(ctx) =>
			get(
				xrpc(config.spindleUrl, `${CI}.listWorkflowDefinitions`, {
					repo: ctx.repo.did,
					ref: "no-such-branch"
				})
			),
		404
	)
	.rejects(
		"running a workflow the repo doesn't have",
		(ctx) =>
			spindlePost(ctx.actor, "org.tangled.event.notifyEvent", {
				repo: ctx.repo.did,
				event: {
					$type: `${CI}.trigger.manual`,
					repo: ctx.repo.did,
					commit: ctx.pushed.sha,
					workflows: ["nope.yml"]
				}
			}),
		400
	);

const hooksNew = settingsAt("hooks/new");

// a button that starts off proves nothing, so see it turn on first
const isOn = (button: Target) => async (ctx: Ctx) =>
	expect(button.locate(ctx.page, ctx)).toBeEnabled();
const isOff = (button: Target) => async (ctx: Ctx) =>
	expect(button.locate(ctx.page, ctx)).toBeDisabled();

flow("a webhook url that isn't http or https is refused and spindle keeps no webhook")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.open(hooksNew)
	.fill(testid("draftUrl"), "https://example.com/hook")
	.step("the add turns on", isOn(testid("add")))
	.fill(testid("draftUrl"), "javascript:alert(1)")
	.step("the add turns off", isOff(testid("add")))
	.step("spindle lists no webhook", async (ctx) => {
		const reply = await serviceDo(
			ctx.actor,
			config.spindleUrl,
			config.spindleDid,
			"org.tangled.webhook.listWebhooks",
			{ params: { repo: ctx.repo.did } }
		);
		expect(reply.body?.webhooks ?? []).toEqual([]);
	});

const secretsNew = settingsAt("pipelines/secrets/new");
const secretsOf = async (ctx: Ctx): Promise<string[]> => {
	const reply = await serviceDo(
		ctx.actor,
		config.spindleUrl,
		config.spindleDid,
		"org.tangled.secret.listSecrets",
		{ params: { repo: ctx.repo.did } }
	);
	expect(reply.status, `spindle answered ${JSON.stringify(reply.body)}`).toBe(200);
	return (reply.body.secrets ?? []).map((secret: { key: string }) => secret.key);
};
const secretsBefore = new WeakMap<Ctx, string[]>();

flow("a secret key with characters a workflow can't name is refused and spindle keeps nothing")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("count spindle's secrets", async (ctx) => {
		secretsBefore.set(ctx, await secretsOf(ctx));
	})
	.open(secretsNew)
	.fill(testid("name"), "not a key!")
	.fill(testid("secretValue"), "hush")
	.click(testid("add"))
	// spindle refusing it is what puts the alert up, so the write is settled by then
	.sees(refusal)
	.at(secretsNew)
	// other flows can share the repo did, so only this key and the count are ours to check
	.step("spindle kept no new secret", async (ctx) => {
		const keys = await secretsOf(ctx);
		expect(keys).not.toContain("not a key!");
		expect(keys).toHaveLength(secretsBefore.get(ctx)!.length);
	});

flow("a repo name with characters a repo can't have is refused and nothing is declared")
	.actor("owner")
	.open(page.newRepo)
	.fill(testid("name"), "not a/repo name")
	.click(testid("submit"))
	.sendsNothing(declarationId)
	.at(page.newRepo);

flow("an issue form with an empty title can't be sent")
	.actor("owner")
	.repo()
	.open(page.newIssue)
	.fill(testid("title"), "a title")
	.step("the submit turns on", isOn(testid("submit")))
	.fill(testid("title"), "   ")
	.step("the submit turns off", isOff(testid("submit")))
	.sendsNothing(ticketId);

const written = new WeakMap<Ctx, { uri: string; cid: string }>();

flow("a comment on an issue that was erased is refused and the knot keeps no comment")
	.actor("owner")
	.repo()
	.step("open an issue and erase it", async (ctx) => {
		const ticket = await tickets.open(ctx.actor, ctx.repo.did, "here and gone");
		written.set(ctx, ticket);
		await erase(ctx.actor, ticket);
	})
	.rejects(
		"commenting on the erased issue",
		(ctx) => comments.add(ctx.actor, ctx.repo.did, written.get(ctx)!, "too late"),
		[400, 404, 409]
	)
	.step("the knot has no comment", async (ctx) => {
		expect(await knotRecords(ctx.repo.did, "org.tangled.feed.comment")).toHaveLength(0);
	});

flow("editing someone else's comment through the api is refused and the comment stays")
	.actor("owner")
	.repo()
	.step("the owner comments on an issue", async (ctx) => {
		const ticket = await tickets.open(ctx.actor, ctx.repo.did, "mine to say");
		const reply = await comments.add(ctx.actor, ctx.repo.did, ticket, "my words");
		expect(reply.status).toBe(200);
		written.set(ctx, { uri: reply.body.uri, cid: reply.body.cid });
	})
	.actor(seeded.charlie)
	.rejects(
		"charlie rewriting the owner's comment",
		(ctx) =>
			editCob(ctx.actor, written.get(ctx)!.uri, "edit", (stored) => ({
				...stored,
				body: { ...stored.body, text: "charlie's words" }
			})),
		403
	)
	.step("the knot still has the owner's words", async (ctx) => {
		const stored = await knotRecord(written.get(ctx)!.uri);
		expect(stored?.value.body.text).toBe("my words");
	});

flow("deleting someone else's repo through the api is refused and the repo stays")
	.actor("owner")
	.repo()
	.actor(seeded.charlie)
	.rejects(
		"charlie deleting the owner's repo",
		(ctx) =>
			serviceDo(ctx.actor, config.knotUrl, config.knotDid, "org.tangled.repo.deleteRepo", {
				json: { repo: ctx.repo.did }
			}),
		[401, 403]
	)
	.step("the knot still has the repo's manifest", async (ctx) => {
		expect(await knotRecord(selfUri(ctx.repo.did, "org.tangled.repo.manifest"))).toBeDefined();
	});

// the knot fetches the head before taking a patch, so an all zero oid gets refused
const headNobodyHas = (ctx: Ctx) =>
	ctx.page.route("**/xrpc/org.tangled.review.submitPatch", async (route) => {
		const body = route.request().postDataJSON();
		const oid = body.patch.head.oid as string;
		await route.fallback({
			postData: JSON.stringify({
				...body,
				patch: { ...body.patch, head: { oid: "0".repeat(oid.length) } }
			})
		});
	});

flow("a pull whose patch the knot refuses leaves no pull ticket behind")
	.actor("owner")
	.repo()
	.push({ "e2e/base.txt": "base\n" })
	.push({ "e2e/feature.txt": "feature\n" }, { branch: "feature", base: "main" })
	.mirrored()
	.open(page.newPull({ from: "feature", into: "main" }))
	.step("the knot will refuse the patch", headNobodyHas)
	.fill(testid("title"), "this one won't take")
	.click(testid("submit"))
	.sends(pullId, knot, { record: { state: "open" } }, "create")
	.trace(pullId, through(knot))
	.refused(patchId, [400, 404, 409, 422])
	// no patch means no diff, so the page deletes the pull ticket it just made
	.sends(pullId, knot, replacing(pullId), "delete")
	.trace(pullId, through(knot, hydrant, bobbin))
	.sees(refusal)
	.step("the knot lists the ticket only as a tombstone", async (ctx) => {
		const listed = await knotRecords(ctx.repo.did, "org.tangled.track.ticket");
		expect(listed.map((one) => one.value.$type)).toEqual(["org.tangled.cob.tombstone"]);
	});

const names = new WeakMap<Ctx, string>();

flow("renaming a repo to a name the owner already has is refused and nothing moves")
	.actor("owner")
	.repo()
	.step("remember the first repo", async (ctx) => {
		names.set(ctx, ctx.repo.name);
	})
	.repo()
	.open(settingsAt("rename"))
	.fill(testid("name"), (ctx) => names.get(ctx)!)
	.click(testid("rename"))
	.sees(refusal)
	.sendsNothing(declarationId)
	.step("the knot's manifest keeps the old name", async (ctx) => {
		expect((await manifestOf(ctx)).declaration).toMatchObject({ name: ctx.repo.name });
	});

const fresh = new WeakMap<Ctx, string>();

flow("a signup with a token the server never sent is refused and makes no account")
	.actor("owner")
	.open(page.profile)
	.step("open the signup verify page signed out", async (ctx) => {
		fresh.set(ctx, `nobody${stamp()}`.slice(0, 18));
		await forgetTheLogin(ctx);
		await ctx.page.goto("/signup/verify");
	})
	.fill(testid("token"), "not-a-real-token")
	.fill(testid("signupUsername"), (ctx) => fresh.get(ctx)!)
	.fill(testid("password"), config.password)
	.click(testid("submit"))
	.sees(refusal)
	.step("the pds has no account by that handle", async (ctx) => {
		const { status } = await get(
			xrpc(config.pdsUrl, "com.atproto.identity.resolveHandle", {
				handle: `${fresh.get(ctx)}.pds.tngl.boltless.dev`
			})
		);
		expect(status).not.toBe(200);
	});
