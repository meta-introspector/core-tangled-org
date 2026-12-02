import { type BrowserContext, type Page, expect, test } from "@playwright/test";

import { accounts } from "../harness/api";
import { owe, settled } from "../harness/chores";
import { type Account } from "../harness/config";
import { sleep } from "../harness/net";
import { watchBrowser } from "../harness/record";
import { browserAuthState, revokeStoredSession, signInHere } from "../harness/signin";

const menu = (tab: Page, who: Account) =>
	tab.getByRole("banner").getByRole("button", { name: who.handle });

// a tab following another one reloads, and has nothing to read until it is back
const authOf = (tab: Page) => browserAuthState(tab).catch(() => null);

const signedInAs = async (tab: Page, who: Account) => {
	const saw = await authOf(tab);
	return saw?.current === who.did && saw.sessions.includes(who.did);
};

const signedOut = async (tab: Page, who: Account) => {
	const saw = await authOf(tab);
	return saw?.current === null && !saw.sessions.includes(who.did);
};

// one browser, so every tab shares the same storage
const tabs = async (context: BrowserContext, count: number) => {
	const opened: Page[] = [];
	for (let i = 0; i < count; i++) {
		const tab = await context.newPage();
		await tab.goto("/", { waitUntil: "networkidle" });
		opened.push(tab);
	}
	return opened;
};

const withAccount = (
	title: string,
	body: (who: Account, context: BrowserContext) => Promise<void>
) =>
	test(title, async ({ browser }) => {
		const who = await accounts.create("tabs");
		const chore = owe(`account ${who.handle}`, { kind: "account", account: who });
		const context = await browser.newContext();
		watchBrowser(context);
		try {
			await body(who, context);
		} finally {
			await context.close();
			await accounts.remove(who).catch(() => {});
			settled(chore);
		}
	});

withAccount(
	"signing in while other tabs are open keeps every tab signed in",
	async (who, context) => {
		const [a, b] = await tabs(context, 2);
		const c = await context.newPage();
		// a pds across the internet, and the did lookup after it, take this long, so the other
		// tabs look for the session before the exchange has stored it
		await c.route("**/oauth/token", async (route) => {
			await sleep(1500);
			await route.continue();
		});
		c.setDefaultTimeout(20_000);
		await c.goto("/login", { waitUntil: "networkidle" });

		await signInHere(c, who);

		for (const tab of [a, b, c])
			await expect.poll(() => signedInAs(tab, who), { timeout: 15_000 }).toBe(true);
		// the other tabs signed it out a moment after it signed in, so it has to stay signed in
		await sleep(3000);
		for (const tab of [a, b, c]) {
			expect(await signedInAs(tab, who)).toBe(true);
			await expect(menu(tab, who)).toBeVisible();
		}
		await c.reload();
		await expect(menu(c, who)).toBeVisible();
	}
);

withAccount("signing out in one tab signs every tab out", async (who, context) => {
	const [a] = await tabs(context, 1);
	await a.goto("/login", { waitUntil: "networkidle" });
	await signInHere(a, who);
	const [b, c] = await tabs(context, 2);
	await expect(menu(c, who)).toBeVisible();

	await menu(b, who).click();
	await b.getByTestId("signOut").click();

	for (const tab of [a, b, c]) {
		await expect.poll(() => signedOut(tab, who), { timeout: 15_000 }).toBe(true);
		await expect(menu(tab, who)).toBeHidden();
	}
});

withAccount("a session the pds revoked is forgotten in every tab", async (who, context) => {
	const [a] = await tabs(context, 1);
	await a.goto("/login", { waitUntil: "networkidle" });
	await signInHere(a, who);
	const [b] = await tabs(context, 1);
	await expect(menu(b, who)).toBeVisible();

	await revokeStoredSession(a, who);
	await a.reload();

	for (const tab of [a, b]) {
		await expect.poll(() => signedOut(tab, who), { timeout: 15_000 }).toBe(true);
		await expect(menu(tab, who)).toBeHidden();
	}
});
