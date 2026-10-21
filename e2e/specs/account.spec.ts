import { expect, type Request, test } from "@playwright/test";

import { config, handleOf } from "../harness/config";
import {
	bobbin,
	type Ctx,
	type Flow,
	field,
	flow,
	git,
	hydrant,
	keys,
	keysNew,
	knotCopy,
	pds,
	profileSettings,
	publicKeyId,
	refsId,
	refusal,
	rkeyOf,
	target,
	testid,
	text,
	through,
	where,
	within
} from "../harness/flow";
import { keyOf, lsRemoteWith, makeKey } from "../harness/git";
import { get, stamp, until, xrpc } from "../harness/net";
import { notificationsOf, putSaved, type Toggles } from "../harness/services";

const files = { "README.md": "pushed with a key from settings\n" };

const addsLaptopKey = (flow: Flow) =>
	flow
		.open(keysNew)
		.fill(testid("name"), "laptop")
		.fill(testid("key"), (ctx) => keyOf(ctx).pub)
		.click(testid("submit"))
		.sends(
			publicKeyId,
			pds,
			(ctx) => ({ record: { name: "laptop", publicKey: keyOf(ctx).pub } }),
			"create"
		)
		.trace(publicKeyId, through(pds, hydrant, bobbin));

const knotTakesTheKey = (ctx: Ctx) =>
	until("the knot should take the key", 30_000, async () => {
		const saw = await lsRemoteWith(ctx);
		return [saw === "listed", saw];
	});

flow("a key added in settings is the key the knot takes for a push")
	.actor("pusher")
	.repo()
	.step("the account makes a key the knot has never heard of", makeKey)
	.step("the knot refuses that key", async (ctx) => {
		expect(await lsRemoteWith(ctx)).not.toBe("listed");
	})

	.use(addsLaptopKey)
	.step("the knot lists the repo for that key", knotTakesTheKey)
	.push(files)
	.follow(refsId, through(git, knotCopy, hydrant, bobbin));

flow("a key added in settings is listed with its fingerprint")
	.actor("lister")
	.step("the account makes a key", makeKey)

	.use(addsLaptopKey)
	.at(keys)
	.sees(text("laptop"))
	// the page computes the fingerprint, ssh-keygen is the reference
	.sees(
		target("the key's fingerprint", (tab, ctx) =>
			within(testid("keyFingerprint"), text(keyOf(ctx).fingerprint)).locate(tab, ctx)
		)
	);

const notAKey = "hello, this is not a key";

flow("a title and some words that are not an ssh key are refused, not saved")
	.actor("typist")
	.open(keysNew)
	.fill(testid("name"), "junk")
	.fill(testid("key"), notAKey)
	.click(testid("submit"))
	.sees(refusal)
	.sendsNothing(publicKeyId)

	.open(keys)
	.sees(testid("settingsEmpty"));

test("a visitor opening the verify email page without a token is told so", async ({ browser }) => {
	const context = await browser.newContext();
	const tab = await context.newPage();
	await tab.goto("/verify/email", { waitUntil: "networkidle" });
	await expect(testid("verificationFailedHeading").locate(tab, {} as Ctx)).toBeVisible();
	await expect(testid("verificationErrorMessage").locate(tab, {} as Ctx)).toBeVisible();
	await expect(testid("emails").locate(tab, {} as Ctx)).toBeVisible();
	await context.close();
});

test("a visitor opening the verify email page with a token nobody issued is told it is invalid", async ({
	browser
}) => {
	const context = await browser.newContext();
	const tab = await context.newPage();
	await tab.goto(`/verify/email?token=not-a-real-token-${stamp()}`, { waitUntil: "networkidle" });
	await expect(testid("verificationFailedHeading").locate(tab, {} as Ctx)).toBeVisible();
	await expect(testid("verificationErrorMessage").locate(tab, {} as Ctx)).toBeVisible();
	await context.close();
});

const notifications = where("the notification settings", () => "/settings/notifications");

const notificationToggle = (key: string) => testid("notificationToggle", { key });

const startedWith = new WeakMap<Ctx, Toggles>();
const noteNotifications = async (ctx: Ctx) => {
	startedWith.set(ctx, await notificationsOf(ctx.actor));
};

// deliberi takes the save, not the pds, so the record holder never sees it
const saves = new WeakMap<Ctx, Promise<Request>>();
const watchTheSave = async (ctx: Ctx) => {
	const sent = ctx.page.waitForRequest(
		(sent) => sent.url().includes("notification.updatePreferences") && sent.method() === "POST"
	);
	sent.catch(() => {});
	saves.set(ctx, sent);
};

const flipped = { emailNotifications: true, followed: false };

flow(
	"notification switches saved in settings are what deliberi keeps and the page shows after a reload"
)
	.actor("reader")
	.step("deliberi's starting preferences", noteNotifications)

	.open(notifications)
	.click(notificationToggle("emailNotifications"))
	.click(notificationToggle("followed"))
	.step("watch for the save", watchTheSave)
	.click(testid("save"))
	.step("the page sent only the two switches that changed", async (ctx) => {
		const sent = await saves.get(ctx)!;
		expect(sent.postDataJSON()).toEqual(flipped);
	})
	.step("deliberi keeps the two and leaves the rest", async (ctx) => {
		await until(`deliberi should keep ${JSON.stringify(flipped)}`, 10_000, async () => {
			const has = await notificationsOf(ctx.actor);
			const want = { ...startedWith.get(ctx)!, ...flipped };
			return [
				JSON.stringify(has, Object.keys(want).sort()) ===
					JSON.stringify(want, Object.keys(want).sort()),
				`it keeps ${JSON.stringify(has)}`
			];
		});
	})
	.reload()
	.step("the page shows the saved switches", async (ctx) => {
		const email = notificationToggle("emailNotifications").locate(ctx.page, ctx);
		const followed = notificationToggle("followed").locate(ctx.page, ctx);
		await expect(email).toBeChecked();
		await expect(followed).not.toBeChecked();
		await expect(testid("save").locate(ctx.page, ctx)).toBeDisabled();
	});

const dangers = [
	{
		open: testid("password"),
		title: "Change password",
		submit: testid("sendResetCodeButton"),
		path: "password"
	},
	{
		open: testid("deactivate"),
		title: "Deactivate account",
		submit: testid("deactivateButton"),
		path: "deactivate"
	},
	{
		open: testid("delete"),
		title: "Delete account",
		submit: testid("sendDeletionCodeButton"),
		path: "delete"
	}
];

const settingsPage = (name: string) => where(`the ${name} form`, () => `/settings/profile/${name}`);

for (const danger of dangers) {
	flow(`the ${danger.path} form stays off until a password is typed and cancel goes back`)
		.actor("owner")

		.open(profileSettings)
		.click(danger.open)
		.at(settingsPage(danger.path))
		.sees(testid("drillDownTitle"))
		.step("the button that acts is off", async (ctx) => {
			await expect(danger.submit.locate(ctx.page, ctx)).toBeDisabled();
		})
		.fill(testid("password"), "not the password")
		.step("the button that acts is on, and is left alone", async (ctx) => {
			await expect(danger.submit.locate(ctx.page, ctx)).toBeEnabled();
		})
		.click(testid("settings"))
		.at(profileSettings)
		.sees(testid("settingsHeaderTitle"));
}

const knotRefusesTheKey = (ctx: Ctx) =>
	until("the knot should refuse the removed key", 60_000, async () => {
		const saw = await lsRemoteWith(ctx);
		return [saw !== "listed", "the knot still lists the repo for it"];
	});

flow("removing a key in settings makes the knot refuse a push with it")
	.actor("pusher")
	.repo()
	.step("the account makes a key", makeKey)
	.use(addsLaptopKey)
	.step("the knot takes the key", knotTakesTheKey)

	.at(keys)
	.sees(text("laptop"))
	.click(testid("confirmDelete"))
	.click(within(testid("deleteConfirm"), testid("confirm")))
	.sends(publicKeyId, pds, (ctx) => ({ rkey: rkeyOf(ctx, publicKeyId) }), "delete")
	.trace(publicKeyId, through(pds, hydrant, bobbin))
	.sees(testid("settingsEmpty"))
	.reload()
	.sees(testid("settingsEmpty"))
	.step("the knot refuses the removed key", knotRefusesTheKey);

// the non-GET requests, which the record holder never sees
const sentByPage = new WeakMap<Ctx, Request[]>();
const watchRequests = async (ctx: Ctx) => {
	const seen: Request[] = [];
	ctx.page.on("request", (sent) => {
		if (!["GET", "OPTIONS", "HEAD"].includes(sent.method())) seen.push(sent);
	});
	sentByPage.set(ctx, seen);
};
const pageSends = (what: string, url: RegExp) => (ctx: Ctx) =>
	until(`the page should send ${what}`, 10_000, async () => {
		const seen = sentByPage.get(ctx)!;
		return [
			seen.some((sent) => url.test(sent.url())),
			`it sent ${seen.map((sent) => `${sent.method()} ${new URL(sent.url()).pathname}`).join(", ") || "nothing"}`
		];
	});

flow("changing the password sends a reset code")
	.actor("pwuser")
	.open(settingsPage("password"))
	.step("watch what the page sends", watchRequests)
	.fill(testid("password"), config.password)
	.click(testid("sendResetCodeButton"))
	.step(
		"the page asks for a reset code",
		pageSends("a password reset request", /requestPasswordReset/)
	);

const signedInAs = (ctx: Ctx) =>
	ctx.page.evaluate(() => localStorage.getItem("tangled.currentDid"));

const repoStatus = async (did: string) =>
	(await get(xrpc(config.pdsUrl, "com.atproto.sync.getRepoStatus", { did }))).body;

flow("deactivating an account deactivates it on the pds and signs the browser out")
	.actor("leaver", { login: "ui" })
	.open(settingsPage("deactivate"))
	.fill(testid("password"), config.password)
	.click(testid("deactivateButton"))
	.step("the pds says the account is not active", (ctx) =>
		until(`the pds should deactivate ${ctx.actor.handle}`, 10_000, async () => {
			const status = await repoStatus(ctx.actor.did);
			return [status?.active === false, `it says ${JSON.stringify(status)}`];
		})
	)
	.step("the browser has forgotten the account", (ctx) =>
		until("the browser should be signed out", 10_000, async () => {
			const did = await signedInAs(ctx);
			return [did === null, `it is signed in as ${did}`];
		})
	);

flow("deleting an account asks the pds to mail a deletion code and asks for it")
	.actor("goner")
	.open(settingsPage("delete"))
	.step("watch what the page sends", watchRequests)
	.fill(testid("password"), config.password)
	.click(testid("sendDeletionCodeButton"))
	.step(
		"the page asks the pds for a deletion code",
		pageSends("a deletion code request", /requestAccountDelete/)
	)
	.sees(field("Deletion code"));

const newHandles = new WeakMap<Ctx, string>();
const pickHandle = async (ctx: Ctx) => {
	newHandles.set(ctx, handleOf(`rn-${stamp()}`));
};
const newHandle = (ctx: Ctx) => newHandles.get(ctx)!;

flow("changing the handle gives the account the new handle")
	.actor("renmr")
	.step("pick a handle", pickHandle)
	.open(settingsPage("handle"))
	.click(testid("ownDomain"))
	.fill(testid("handle"), newHandle)
	.click(testid("submit"))
	.step("the pds knows the account by the new handle", (ctx) =>
		until(`the pds should call ${ctx.actor.did} ${newHandle(ctx)}`, 15_000, async () => {
			const { body } = await get(
				xrpc(config.pdsUrl, "com.atproto.repo.describeRepo", { repo: ctx.actor.did })
			);
			return [body?.handle === newHandle(ctx), `it says ${body?.handle}`];
		})
	)
	.open(where("the profile at the new handle", (ctx) => `/${newHandle(ctx)}`))
	.sees(
		target("the new handle", (tab, ctx) =>
			tab.getByText(newHandle(ctx), { exact: true }).first()
		)
	);

flow("a new account's first preferences save is taken without a retry")
	.actor("fresh")
	.step("saves a knot at once", async (ctx) => {
		const reply = await putSaved(ctx.actor, { knots: ["a.knot.test"], spindles: [] });
		expect(reply.status, `pocket answered ${JSON.stringify(reply.body)}`).toBe(200);
	});
