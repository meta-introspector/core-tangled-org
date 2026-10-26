import { expect } from "@playwright/test";

import { preauthorize } from "../harness/api";
import { config, seeded, type Account } from "../harness/config";
import { button, field, flow, page, testid, where, type Ctx } from "../harness/flow";
import { request, stamp } from "../harness/net";
import { signupToken } from "../harness/processes";
import { forgetTheLogin } from "../harness/shared";
import { pushedRequest } from "../harness/signin";

const COMPLETE_SIGNUP = "/xrpc/org.tangled.temp.account.completeSignup";
const pdsOrigin = new URL(config.pdsUrl).origin;

interface Signup {
	email: string;
	username: string;
	made?: Account;
	pdsPages: string[];
}

const signups = new WeakMap<Ctx, Signup>();
const signupOf = (ctx: Ctx) => {
	if (!signups.has(ctx)) {
		const username = `signup-${stamp()}`;
		signups.set(ctx, { email: `${username}@pds.tngl.boltless.dev`, username, pdsPages: [] });
	}
	return signups.get(ctx)!;
};
const madeBy = (ctx: Ctx) => {
	const made = signupOf(ctx).made;
	if (!made) throw new Error("the signup made no account yet");
	return made;
};

const signupPage = where("the sign up page", () => "/signup");
const emailedLink = where(
	"the link from the signup email",
	(ctx) => `/signup/verify?token=${signupToken(signupOf(ctx).email)}`
);
const welcome = where("the welcome page", () => "/welcome");

const beginSignup = (name: string) =>
	flow(name)
		.actor("guest", { login: "ui" })
		.open(page.profile)
		.step("signs out", forgetTheLogin)
		.open(signupPage)
		.fill(testid("email"), (ctx) => signupOf(ctx).email)
		.click(button("Sign up"))
		.sees(testid("checkEmailTitle"))
		.open(emailedLink)
		.step("notes every page it opens on the pds", async (ctx) => {
			ctx.page.on("request", (request) => {
				if (request.isNavigationRequest() && new URL(request.url()).origin === pdsOrigin)
					signupOf(ctx).pdsPages.push(request.url());
			});
		})
		.fill(field("Username"), (ctx) => signupOf(ctx).username)
		.fill(field("Password"), config.password);

const createAccount = async (ctx: Ctx) => {
	const signup = signupOf(ctx);
	const [response] = await Promise.all([
		ctx.page.waitForResponse((reply) => new URL(reply.url()).pathname === COMPLETE_SIGNUP),
		button("Create account").locate(ctx.page, ctx).click()
	]);
	expect(response.status()).toBe(200);
	const { did, handle } = await response.json();
	signup.made = { name: signup.username, handle, did };
	ctx.owe(`account ${handle}`, { kind: "account", account: signup.made });
};

beginSignup("signing up signs the new account in to tangled without the pds pages")
	.step("creates the account", createAccount)
	.at(welcome, 20_000)
	.step("the browser holds a session for the new account", async (ctx) => {
		const { did } = madeBy(ctx);
		const stored = await ctx.page.evaluate(() => ({
			active: localStorage.getItem("tangled.currentDid"),
			sessions: Object.keys(JSON.parse(localStorage.getItem("atcute-oauth:sessions") ?? "{}"))
		}));
		expect(stored).toEqual({ active: did, sessions: [did] });
	})
	.step("it never opened a pds page", async (ctx) => {
		expect(signupOf(ctx).pdsPages).toEqual([]);
	});

beginSignup("a signup the pds can't sign in goes to the pds sign in with the handle filled")
	.step("deliberi gets no oauth request, like on a pds without the route", async (ctx) => {
		await ctx.page.route(`**${COMPLETE_SIGNUP}`, async (route) => {
			const { requestUri: _, ...input } = route.request().postDataJSON();
			await route.continue({ postData: JSON.stringify(input) });
		});
	})
	.step("creates the account", createAccount)
	.step("lands on the pds sign in with the handle filled", async (ctx) => {
		const { handle } = madeBy(ctx);
		await ctx.page.waitForURL(
			(url) => url.origin === pdsOrigin && url.pathname === "/oauth/authorize"
		);
		await expect
			.poll(() =>
				ctx.page
					.locator("input")
					.evaluateAll(
						(inputs, value) =>
							inputs.some((input) => (input as HTMLInputElement).value === value),
						handle
					)
			)
			.toBe(true);
	});

flow("the pds refuses to sign in an account that isn't new or a client it doesn't list")
	.actor("fresh")
	.step("an account that signed in before is refused", async () => {
		const { status, body } = await preauthorize(seeded.alice.did, await pushedRequest());
		expect(status).toBe(403);
		// on a stack up for under 5 minutes alice is still new, but setup already signed her in
		expect(["account is not new", "account already authorized a client"]).toContain(
			body.message
		);
	})
	.step("a client outside the list is refused", async (ctx) => {
		const loopback = {
			client_id: "http://localhost",
			redirect_uris: ["http://127.0.0.1/"],
			scope: "atproto"
		};
		const { status, body } = await preauthorize(ctx.actor.did, await pushedRequest(loopback));
		expect(status).toBe(403);
		expect(body.message).toBe("client is not allowed");
	})
	.step("without the admin password the pds says nothing else", async (ctx) => {
		const { status } = await request(`${config.pdsUrl}/_preauthorize`, {
			method: "POST",
			json: { did: ctx.actor.did, requestUri: await pushedRequest() }
		});
		expect(status).toBe(401);
	});
