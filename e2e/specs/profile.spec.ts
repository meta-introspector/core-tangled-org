import { expect } from "@playwright/test";

import { getOk, pdsCall } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	component,
	type Ctx,
	flow,
	followId,
	hydrant,
	not,
	page,
	pds,
	profileId,
	profileSettings,
	publicKeyId,
	refusal,
	target,
	testid,
	text,
	through,
	vouchId,
	where,
	within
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
	.click(within(component("UserProfileChrome"), testid("setEditing")))
	.fill(within(component("ProfileEditForm"), testid("description")), "after")
	.click(within(component("ProfileEditForm"), testid("submit")))
	.sends(profileId, pds, bioAfter, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the pin, the pronouns, the location and the link", keepsTheRest)
	.sees(within(testid("profileBio"), text("after")))
	.reload()
	.sees(within(testid("profileBio"), text("after")))
	.sees(testid("profilePronouns", { pronouns: "she/her" }))
	.sees(pinnedRepo);

const firstSave = within(component("SettingsHeader"), testid("save"));

flow("editing the bio in profile settings keeps the pinned repo and the other fields")
	.actor("owner")
	.repo()
	.step("a profile with a pin, pronouns, a location and a link", writeRichProfile)

	.open(profileSettings)
	.fill(within(component("ProfileSettingsForm"), testid("formDescription")), "after")
	.click(firstSave)
	.sends(profileId, pds, bioAfter, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the pin, the pronouns, the location and the link", keepsTheRest)
	.reload()
	.step("the settings form shows the saved bio", async (ctx) => {
		await expect(
			within(component("ProfileSettingsForm"), testid("formDescription")).locate(
				ctx.page,
				ctx
			)
		).toHaveValue("after");
	})
	.open(page.profile)
	.sees(within(testid("profileBio"), text("after")))
	.sees(pinnedRepo);

// the pages never ask for size=52&format=png, so no cached placeholder can answer it
const servedAvatar = (ctx: Ctx) =>
	contentTypeOf(
		`${config.webUrl}/avatar/${encodeURIComponent(ctx.actor.did)}?size=52&format=png`
	);

flow("an avatar uploaded in the settings is the picture the avatar service serves")
	.actor("owner")

	.open(avatarSettings)
	// the input hides behind a browse button, so a visible filter can't find it
	.step("choose the picture", (ctx) =>
		ctx.page.locator('[data-testid="avatarFileInput"]').setInputFiles(picture)
	)
	.click(testid("uploadAvatar"))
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
	.click(within(component("UserProfileChrome"), testid("setEditing")))
	.fill(testid("socialLink", { index: 0 }), scripted)
	.click(within(component("ProfileEditForm"), testid("submit")))
	.sends(profileId, pds, { record: { links: [scripted] } }, "put")
	.trace(profileId, through(pds, hydrant, bobbin))
	.sees(not(javascriptLink))
	.reload()
	.sees(not(javascriptLink));

flow("the profile settings refuse a link that is not http or https and write nothing")
	.actor("owner")

	.open(profileSettings)
	.fill(testid("formLink", { index: 0 }), scripted)
	.click(firstSave)
	.sees(refusal)
	.sendsNothing(profileId)
	.step("the pds profile has no link", async (ctx) => {
		expect((await profileOnPds(ctx)).links).toBeUndefined();
	});

const welcome = where("the welcome wizard", () => "/welcome");

const next = testid("handleNext");
const unfollowed = target("the Unfollow that replaced it", (tab) =>
	testid("follow", { following: "true" })
		.locate(tab, null as any)
		.first()
);
const firstFollow = target("the first Follow on the discover step", (tab) =>
	testid("follow", { following: "false" })
		.locate(tab, null as any)
		.first()
);

const throughTheProfileStep = (name: string) =>
	flow(name)
		.actor("newbie", { login: "ui" })
		.open(welcome)
		.sees(within(component("ProfileStep"), testid("stepHeaderTitle")))
		.step("picks a picture", (ctx) =>
			testid("welcomeAvatarInput").locate(ctx.page, ctx).setInputFiles(picture)
		)
		.fill(within(component("ProfileStep"), testid("draftDescription")), "i write small tools")
		.fill(within(component("ProfileStep"), testid("draftPronouns")), "she/her")
		.fill(within(component("ProfileStep"), testid("draftWebsite")), "example.com")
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
		.sees(within(component("EmailsStep"), testid("stepHeaderTitle")));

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
	.sees(within(testid("profileBio"), text("i write small tools")))
	.sees(testid("profilePronouns", { pronouns: "she/her" }));

// advance() ignores nextReady, so discover can be skipped on purpose
throughTheProfileStep("the discover step can be skipped without following anyone")
	.click(next)
	.sees(within(component("SocialStep"), testid("stepHeaderTitle")))
	.click(next)
	.sees(within(component("KeysStep"), testid("stepHeaderTitle")));

throughTheProfileStep("following someone on the discover step lets the wizard go on")
	.click(next)
	.sees(within(component("SocialStep"), testid("stepHeaderTitle")))
	.click(firstFollow)
	.sends(followId, pds, { collection: followId.nsid }, "put")
	.trace(followId, through(pds, hydrant, bobbin))
	.sees(unfollowed)
	.click(next)
	.sees(within(component("KeysStep"), testid("stepHeaderTitle")));

const lastStep = testid("handleNext");
const wizardKey = { name: "wizard-laptop" };

flow("a new account goes through the whole welcome wizard")
	.actor("newbie", { login: "ui" })
	.step("the account makes a key to add", makeKey)
	.open(welcome)
	.sees(within(component("ProfileStep"), testid("stepHeaderTitle")))
	.step("picks a picture", (ctx) =>
		testid("welcomeAvatarInput").locate(ctx.page, ctx).setInputFiles(picture)
	)
	.fill(within(component("ProfileStep"), testid("draftDescription")), "i write small tools")
	.fill(within(component("ProfileStep"), testid("draftPronouns")), "she/her")
	.fill(within(component("ProfileStep"), testid("draftWebsite")), "example.com")
	.click(next)
	.trace(profileId, through(pds, hydrant, bobbin))
	.click(next)
	.click(firstFollow)
	.trace(followId, through(pds, hydrant, bobbin))
	.sees(unfollowed)
	.click(next)
	.sees(within(component("KeysStep"), testid("stepHeaderTitle")))
	.fill(within(component("KeysStep"), testid("name")), wizardKey.name)
	.fill(within(component("KeysStep"), testid("key")), (ctx) => keyOf(ctx).pub)
	.click(within(component("KeysStep"), testid("submit")))
	.sends(
		publicKeyId,
		pds,
		(ctx) => ({ record: { name: wizardKey.name, publicKey: keyOf(ctx).pub } }),
		"create"
	)
	.trace(publicKeyId, through(pds, hydrant, bobbin))
	.click(next)
	.sees(within(component("FinishStep"), testid("stepHeaderTitle")))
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
			xrpc(config.bobbinUrl, "org.tangled.actor.getProfile", {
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
	.sees(within(component("ProfileStep"), testid("stepHeaderTitle")));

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
const vouchModal = testid("vouch");
const vouchTrigger = testid("vouchTrigger");
const vouchStanding = (standing: "vouch" | "denounce" | "none") =>
	testid("vouchTrigger", { standing });
const vouchOption = (choice: string) => within(vouchModal, testid("setChoice", { value: choice }));
const saveVouch = within(vouchModal, testid("save"));
const reasonBox = testid("reason");

flow("changing a vouch to a denounce keeps the new reason and the same record")
	.actor("friend")
	.step("remember the friend", remember("friend"))
	.actor("fan")

	.open(friendsProfile)
	.click(vouchTrigger)
	.click(vouchOption("vouch"))
	.fill(reasonBox, "knows their stuff")
	.click(saveVouch)
	.trace(vouchId, through(pds, hydrant, bobbin))
	.sees(vouchStanding("vouch"))

	.click(vouchTrigger)
	.click(vouchOption("denounce"))
	.fill(reasonBox, "changed my mind")
	.click(saveVouch)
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
	.sees(not(vouchModal))
	.sees(vouchStanding("denounce"))
	.sees(not(vouchStanding("vouch")))
	.step(
		"the pds has one vouch record and it is a denounce",
		vouchedBy({ kind: "denounce", reason: "changed my mind" })
	)
	.reload()
	.sees(vouchStanding("denounce"));

const signup = where("the sign up page", () => "/signup");
const signupMail = `signup-${stamp()}@e2e.test`;

flow("signing up with an email says to check the mail")
	.actor("guest", { login: "ui" })
	.open(page.profile)
	.step("signs out", forgetTheLogin)
	.open(signup)
	.sees(not(testid("signupUnavailable")))
	.fill(testid("email"), signupMail)
	.step("the sign up button is on", async (ctx) => {
		await expect(testid("submit").locate(ctx.page, ctx)).toBeEnabled();
	})
	.click(testid("submit"))
	.sees(testid("checkEmailTitle"))
	.sees(text(signupMail));

flow("vouching for someone and withdrawing it")
	.actor("friend")
	.step("remember who is being vouched for", remember("friend"))
	.actor("fan")

	.open(friendsProfile)
	.click(vouchTrigger)
	.click(vouchOption("vouch"))
	.fill(reasonBox, "knows their stuff")
	.click(saveVouch)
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
	.sees(not(vouchStanding("vouch")))
	.trace(vouchId, through(pds, hydrant, bobbin))
	.step(
		"the pds has the vouch and its reason",
		vouchedBy({ kind: "vouch", reason: "knows their stuff" })
	)
	.sees(vouchStanding("vouch"))
	.reload()
	.sees(vouchStanding("vouch"))

	.click(vouchTrigger)
	.click(vouchOption("none"))
	.click(saveVouch)
	.sends(vouchId, pds, (ctx) => ({ rkey: recall(ctx, "friend").did }), "delete")
	.sees(vouchStanding("vouch"))
	.trace(vouchId, through(pds, hydrant, bobbin))
	// the open dialog has a second Vouch button, so wait for it to close first
	.sees(not(vouchModal))
	.sees(vouchStanding("none"))
	.step("the pds has dropped the vouch", vouchedBy(undefined))
	.reload()
	.sees(vouchStanding("none"))
	.sees(not(vouchStanding("vouch")));
