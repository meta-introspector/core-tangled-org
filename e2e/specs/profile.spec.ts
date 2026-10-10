import { expect } from "@playwright/test";

import { getOk, pdsCall } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	button,
	type Ctx,
	field,
	flow,
	followId,
	heading,
	hydrant,
	inVouchDialog,
	not,
	page,
	pds,
	placeholder,
	profileId,
	profileSettings,
	publicKeyId,
	target,
	text,
	through,
	vouchDialog,
	vouchId,
	where
} from "../harness/flow";
import { keyOf, makeKey } from "../harness/git";
import { contentTypeOf, get, stamp, until, xrpc } from "../harness/net";
import { forgetTheLogin, pdsRecordUrl, picture, recall, remember } from "../harness/shared";
import { type Profile } from "../harness/lexicons";

const avatarSettings = where("the avatar settings", () => "/settings/profile/avatar");

const richProfile = (ctx: Ctx) =>
	({
		$type: "org.tangled.actor.profile",
		description: "before",
		pronouns: "she/her",
		location: "the knot",
		links: ["https://example.com/me"],
		pinnedRepositories: [ctx.repo.did]
	}) satisfies Profile;

// the ui can't pin a repo, so the pin has to be written from node
const writeRichProfile = async (ctx: Ctx) => {
	const written = await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
		collection: profileId.nsid,
		rkey: "self",
		record: richProfile(ctx)
	});
	await bobbin.indexed(written);
};

const pinnedRepo = target("the pinned repo", (tab, ctx) =>
	tab.getByRole("link", { name: ctx.repo.name, exact: true }).first()
);

const profileOnPds = async (ctx: Ctx) =>
	(await getOk(pdsRecordUrl(ctx.actor.did, profileId.nsid, "self"))).value;

const bioAfter = (ctx: Ctx) => ({ record: { ...richProfile(ctx), description: "after" } });

const keepsTheRest = async (ctx: Ctx) => {
	const { description, ...rest } = richProfile(ctx);
	expect(await profileOnPds(ctx)).toMatchObject({ ...rest, description: "after" });
};

flow("editing the bio on the profile page keeps the pinned repo and the other fields")
	.actor("owner")
	.repo()
	.step("a profile with a pin, pronouns, a location and a link", writeRichProfile)

	.open(page.profile)
	.sees(pinnedRepo)
	.click(button("Edit"))
	.fill(field("Bio"), "after")
	.click(button("Save"))
	.sends(profileId, pds, bioAfter, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the pin, the pronouns, the location and the link", keepsTheRest)
	.sees(text("after"))
	.reload()
	.sees(text("after"))
	.sees(text("she/her"))
	.sees(pinnedRepo);

const firstSave = target("the first Save", (tab) =>
	tab.getByRole("button", { name: "Save", exact: true }).first()
);

flow("editing the bio in profile settings keeps the pinned repo and the other fields")
	.actor("owner")
	.repo()
	.step("a profile with a pin, pronouns, a location and a link", writeRichProfile)

	.open(profileSettings)
	.fill(field("Bio"), "after")
	.click(firstSave)
	.sends(profileId, pds, bioAfter, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the pin, the pronouns, the location and the link", keepsTheRest)
	.reload()
	.step("the settings form shows the saved bio", async (ctx) => {
		await expect(field("Bio").locate(ctx.page, ctx)).toHaveValue("after");
	})
	.open(page.profile)
	.sees(text("after"))
	.sees(pinnedRepo);

// the pages never ask for size=52&format=png, so no cached placeholder can answer it
const servedAvatar = (ctx: Ctx) =>
	contentTypeOf(
		`${config.webUrl}/avatar/${encodeURIComponent(ctx.actor.did)}?size=52&format=png`
	);

flow("an avatar uploaded in the settings is the picture the avatar service serves")
	.actor("owner")

	.open(avatarSettings)
	.step("choose the picture", (ctx) =>
		ctx.page.locator("input[type=file]").setInputFiles(picture)
	)
	.click(button("Upload"))
	.sends(profileId, pds, { record: { avatar: { mimeType: "image/png" } } }, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the avatar service serves the picture and not a placeholder", async (ctx) => {
		expect(await servedAvatar(ctx)).toBe("image/png");
	});

const javascriptLink = target("a link that runs javascript", (tab) =>
	tab.locator('a[href^="javascript:" i]')
);
const scripted = "javascript:alert(1)";

flow("a javascript: link in a profile is not shown as a link")
	.actor("owner")

	.open(page.profile)
	.click(button("Edit"))
	.fill(placeholder("Social link 1"), scripted)
	.click(button("Save"))
	.sends(profileId, pds, { record: { links: [scripted] } }, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.sees(not(javascriptLink))
	.reload()
	.sees(not(javascriptLink));

flow("the profile settings refuse a link that is not http or https and write nothing")
	.actor("owner")

	.open(profileSettings)
	.fill(field("Link 1"), scripted)
	.click(firstSave)
	.sees(text("Links must use http or https."))
	.sendsNothing(profileId)
	.step("the pds profile has no link", async (ctx) => {
		expect((await profileOnPds(ctx)).links).toBeUndefined();
	});

const welcome = where("the welcome wizard", () => "/welcome");

const next = button("Next");
const unfollowed = target("the Unfollow that replaced it", (tab) =>
	tab.getByRole("button", { name: "Unfollow", exact: true }).first()
);
const firstFollow = target("the first Follow on the discover step", (tab) =>
	tab.getByRole("button", { name: "Follow", exact: true }).first()
);

const throughTheProfileStep = (name: string) =>
	flow(name)
		.actor("newbie", { login: "ui" })
		.open(welcome)
		.sees(heading("Welcome!"))
		.step("picks a picture", (ctx) =>
			ctx.page.locator("input[type=file]").setInputFiles(picture)
		)
		.fill(field("Bio"), "i write small tools")
		.fill(field("Pronouns"), "she/her")
		.fill(field("Website"), "example.com")
		.click(next)
		.sends(
			profileId,
			pds,
			{
				record: {
					description: "i write small tools",
					pronouns: "she/her",
					links: ["https://example.com/"]
				}
			},
			"put"
		)
		.trace(profileId, through(pds, hydrant, bobbin))
		.sees(heading("Verify your emails"));

throughTheProfileStep("the welcome wizard saves a new account's profile and goes on")
	.step("the pds keeps the picture, the words and the link", async (ctx) => {
		const value = await profileOnPds(ctx);
		expect(value).toMatchObject({
			description: "i write small tools",
			pronouns: "she/her",
			links: ["https://example.com/"]
		});
		expect(value.avatar?.ref?.$link, "the profile has no avatar").toBeTruthy();
	})
	.open(page.profile)
	.sees(text("i write small tools"))
	.sees(text("she/her"));

// advance() ignores nextReady, so discover can be skipped on purpose
throughTheProfileStep("the discover step can be skipped without following anyone")
	.click(next)
	.sees(heading("Discover"))
	.click(next)
	.sees(heading("Add SSH keys"));

throughTheProfileStep("following someone on the discover step lets the wizard go on")
	.click(next)
	.sees(heading("Discover"))
	.click(firstFollow)
	.sends(followId, pds, { collection: followId.nsid }, "put")
	.trace(followId, through(pds, hydrant, bobbin))
	.sees(unfollowed)
	.click(next)
	.sees(heading("Add SSH keys"));

const lastStep = button("Finish");
const wizardKey = { name: "wizard-laptop" };

flow("a new account goes through the whole welcome wizard")
	.actor("newbie", { login: "ui" })
	.step("the account makes a key to add", makeKey)
	.open(welcome)
	.sees(heading("Welcome!"))
	.step("picks a picture", (ctx) => ctx.page.locator("input[type=file]").setInputFiles(picture))
	.fill(field("Bio"), "i write small tools")
	.fill(field("Pronouns"), "she/her")
	.fill(field("Website"), "example.com")
	.click(next)
	.trace(profileId, through(pds, hydrant, bobbin))
	.click(next)
	.click(firstFollow)
	.trace(followId, through(pds, hydrant, bobbin))
	.sees(unfollowed)
	.click(next)
	.sees(heading("Add SSH keys"))
	.fill(field("Key name"), wizardKey.name)
	.fill(field("Public key"), (ctx) => keyOf(ctx).pub)
	.click(button("Add key"))
	.sends(
		publicKeyId,
		pds,
		(ctx) => ({ record: { name: wizardKey.name, publicKey: keyOf(ctx).pub } }),
		"create"
	)
	.trace(publicKeyId, through(pds, hydrant, bobbin))
	.click(next)
	.sees(heading("You're all set!"))
	.click(lastStep)
	.at(where("the home page", () => "/"));

// accounts.create already wrote an empty profile, so this takes it back out
const withoutProfile = async (ctx: Ctx) => {
	await pdsCall(ctx.actor, "com.atproto.repo.deleteRecord", {
		collection: profileId.nsid,
		rkey: "self"
	});
	// the home page asks bobbin, so wait for bobbin to say the profile is gone
	await until("bobbin should have no profile", 15_000, async () => {
		const { status } = await get(
			xrpc(config.bobbinUrl, "sh.tangled.actor.getProfile", {
				actor: `at://${ctx.actor.did}/${profileId.nsid}/self`
			})
		);
		return [status === 404, `getProfile answered ${status}`];
	});
};

flow("an account with no profile record is sent to the welcome wizard from the home page")
	.actor("blank", { login: "ui" })
	.step("the profile record is taken away", withoutProfile)
	.open(where("the home page", () => "/"))
	.at(welcome)
	.sees(heading("Welcome!"));

const ownHandle = target("the account's handle", (tab, ctx) =>
	tab.getByText(ctx.actor.handle, { exact: true }).first()
);

flow("an account with no profile record can open its own profile page")
	.actor("blank", { login: "ui" })
	.step("the profile record is taken away", withoutProfile)
	.open(page.profile)
	.sees(ownHandle);

const vouchedBy = (expected: Record<string, unknown> | undefined) => async (ctx: Ctx) => {
	const { status, body } = await get(
		pdsRecordUrl(ctx.actor.did, vouchId.nsid, recall(ctx, "friend").did)
	);
	if (expected === undefined)
		expect(status, `the pds still has it: ${JSON.stringify(body)}`).toBe(400);
	else expect(body.value).toMatchObject(expected);
};

const friendsProfile = where("the friend's profile", (ctx) => `/${recall(ctx, "friend").handle}`);
const reasonBox = placeholder("Write a reason...");

flow("changing a vouch to a denounce keeps the new reason and the same record")
	.actor("friend")
	.step("remember the friend", remember("friend"))
	.actor("fan")

	.open(friendsProfile)
	.click(button("Vouch"))
	.click(inVouchDialog("Vouch"))
	.fill(reasonBox, "knows their stuff")
	.click(inVouchDialog("Save"))
	.trace(vouchId, through(pds, hydrant, bobbin))
	.sees(button("Vouched"))

	.click(button("Vouched"))
	.click(inVouchDialog("Denounce"))
	.fill(reasonBox, "changed my mind")
	.click(inVouchDialog("Update"))
	.sends(
		vouchId,
		pds,
		(ctx) => ({
			rkey: recall(ctx, "friend").did,
			record: { kind: "denounce", reason: "changed my mind" }
		}),
		"put"
	)
	.trace(vouchId, through(pds, hydrant, bobbin))
	.sees(not(vouchDialog))
	.sees(button("Denounced"))
	.sees(not(button("Vouched")))
	.step(
		"the pds has one vouch record and it is a denounce",
		vouchedBy({ kind: "denounce", reason: "changed my mind" })
	)
	.reload()
	.sees(button("Denounced"));

const signup = where("the sign up page", () => "/signup");
const signupMail = `signup-${stamp()}@e2e.test`;

flow("signing up with an email says to check the mail")
	.actor("guest", { login: "ui" })
	.open(page.profile)
	.step("signs out", forgetTheLogin)
	.open(signup)
	.sees(not(text("Signup is temporarily unavailable")))
	.fill(field("Email"), signupMail)
	.step("the sign up button is on", async (ctx) => {
		await expect(button("Sign up").locate(ctx.page, ctx)).toBeEnabled();
	})
	.click(button("Sign up"))
	.sees(heading("Check your email"))
	.sees(text(signupMail));

flow("vouching for someone and withdrawing it")
	.actor("friend")
	.step("remember who is being vouched for", remember("friend"))
	.actor("fan")

	.open(friendsProfile)
	.click(button("Vouch"))
	.click(inVouchDialog("Vouch"))
	.fill(placeholder("Write a reason..."), "knows their stuff")
	.click(inVouchDialog("Save"))
	.sends(
		vouchId,
		pds,
		(ctx) => ({
			rkey: recall(ctx, "friend").did,
			record: { kind: "vouch", reason: "knows their stuff" }
		}),
		"put"
	)
	// the dialog waits on bobbin before it closes, so the trigger changes late
	.sees(not(button("Vouched")))
	.trace(vouchId, through(pds, hydrant, bobbin))
	.step(
		"the pds has the vouch and its reason",
		vouchedBy({ kind: "vouch", reason: "knows their stuff" })
	)
	.sees(button("Vouched"))
	.reload()
	.sees(button("Vouched"))

	.click(button("Vouched"))
	.click(inVouchDialog("None"))
	.click(inVouchDialog("Update"))
	.sends(vouchId, pds, (ctx) => ({ rkey: recall(ctx, "friend").did }), "delete")
	.sees(button("Vouched"))
	.trace(vouchId, through(pds, hydrant, bobbin))
	// the open dialog has a second Vouch button, so wait for it to close first
	.sees(not(vouchDialog))
	.sees(button("Vouch"))
	.step("the pds has dropped the vouch", vouchedBy(undefined))
	.reload()
	.sees(button("Vouch"))
	.sees(not(button("Vouched")));
