import { expect, type Request, test } from "@playwright/test";

import { config, handleOf } from "../harness/config";
import {
	bobbin,
	button,
	confirmDelete,
	type Ctx,
	type Flow,
	field,
	flow,
	git,
	heading,
	hydrant,
	keys,
	keysNew,
	knotCopy,
	link,
	pds,
	profileSettings,
	publicKeyId,
	refsId,
	rkeyOf,
	target,
	text,
	through,
	where
} from "../harness/flow";
import { keyOf, lsRemoteWith, makeKey } from "../harness/git";
import { get, stamp, until, xrpc } from "../harness/net";
import { notificationsOf, putSaved, type Toggles } from "../harness/services";

const files = { "README.md": "pushed with a key from settings\n" };

const addsLaptopKey = (flow: Flow) =>
	flow
		.open(keysNew)
		.fill(field("Title"), "laptop")
		.fill(field("Key"), (ctx) => keyOf(ctx).pub)
		.click(button("Add"))
		.sends(
			publicKeyId,
			pds,
			(ctx) => ({ record: { name: "laptop", key: keyOf(ctx).pub } }),
			"create"
		)
		// hydrant only follows org.tangled.*, so bobbin never sees this key record
		.trace(publicKeyId, through(pds));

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
	.sees(target("the key's fingerprint", (tab, ctx) => tab.getByText(keyOf(ctx).fingerprint)));

const notAKey = "hello, this is not a key";

flow("a title and some words that are not an ssh key are refused, not saved")
	.actor("typist")
	.open(keysNew)
	.fill(field("Title"), "junk")
	.fill(field("Key"), notAKey)
	.click(button("Add"))
	.sendsNothing(publicKeyId)

	.open(keys)
	.sees(text("No keys added yet"));

test("a visitor opening the verify email page without a token is told so", async ({ browser }) => {
	const context = await browser.newContext();
	const tab = await context.newPage();
	await tab.goto("/verify/email", { waitUntil: "networkidle" });
	await expect(tab.getByRole("heading", { name: "Verification failed" })).toBeVisible();
	await expect(tab.getByText("This verification link is missing its token.")).toBeVisible();
	await expect(tab.getByRole("link", { name: "Go to email settings" })).toBeVisible();
	await context.close();
});

test("a visitor opening the verify email page with a token nobody issued is told it is invalid", async ({
	browser
}) => {
	const context = await browser.newContext();
	const tab = await context.newPage();
	await tab.goto(`/verify/email?token=not-a-real-token-${stamp()}`, { waitUntil: "networkidle" });
	await expect(tab.getByRole("heading", { name: "Verification failed" })).toBeVisible();
	await expect(
		tab.getByText("The verification link is invalid or has already been used.")
	).toBeVisible();
	await context.close();
});

const notifications = where("the notification settings", () => "/settings/notifications");

const toggle = (label: string) =>
	target(`the ${label} switch`, (tab) => tab.getByRole("switch", { name: label, exact: true }));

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
	.click(toggle("Email notifications"))
	.click(toggle("New followers"))
	.step("watch for the save", watchTheSave)
	.click(button("Save"))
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
		const email = toggle("Email notifications").locate(ctx.page, ctx);
		const followed = toggle("New followers").locate(ctx.page, ctx);
		await expect(email).toBeChecked();
		await expect(followed).not.toBeChecked();
		await expect(button("Save").locate(ctx.page, ctx)).toBeDisabled();
	});

const dangers = [
	{
		open: "Change password",
		title: "Change password",
		label: "Current password",
		submit: "Send reset code",
		path: "password"
	},
	{
		open: "Deactivate account",
		title: "Deactivate account",
		label: "Password",
		submit: "Deactivate",
		path: "deactivate"
	},
	{
		open: "Delete account",
		title: "Delete account",
		label: "Password",
		submit: "Send deletion code",
		path: "delete"
	}
];

const settingsPage = (name: string) => where(`the ${name} form`, () => `/settings/profile/${name}`);

for (const danger of dangers) {
	flow(
		`the ${danger.open.toLowerCase()} form stays off until a password is typed and cancel goes back`
	)
		.actor("owner")

		.open(profileSettings)
		.click(link(danger.open))
		.at(settingsPage(danger.path))
		.sees(heading(danger.title))
		.step("the button that acts is off", async (ctx) => {
			await expect(button(danger.submit).locate(ctx.page, ctx)).toBeDisabled();
		})
		.fill(field(danger.label), "not the password")
		.step("the button that acts is on, and is left alone", async (ctx) => {
			await expect(button(danger.submit).locate(ctx.page, ctx)).toBeEnabled();
		})
		.click(link("Cancel"))
		.at(profileSettings)
		.sees(heading("Profile"));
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
	.click(button("Delete"))
	.click(confirmDelete)
	.sends(publicKeyId, pds, (ctx) => ({ rkey: rkeyOf(ctx, publicKeyId) }), "delete")
	.trace(publicKeyId, through(pds))
	.sees(text("No keys added yet"))
	.reload()
	.sees(text("No keys added yet"))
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
	.fill(field("Current password"), config.password)
	.click(button("Send reset code"))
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
	.fill(field("Password"), config.password)
	.click(button("Deactivate"))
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
	.fill(field("Password"), config.password)
	.click(button("Send deletion code"))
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
	.click(
		target("the own domain switch", (tab) =>
			tab.getByRole("switch", { name: "I have my own domain" })
		)
	)
	.fill(field("Handle"), newHandle)
	.click(button("Save"))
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
