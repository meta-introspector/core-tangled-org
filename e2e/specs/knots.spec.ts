import { expect } from "@playwright/test";

import { getOk } from "../harness/api";
import { config } from "../harness/config";
import {
	button,
	type Ctx,
	field,
	flow,
	heading,
	knots,
	link,
	newKnot,
	newSpindle,
	not,
	page,
	spindles,
	target,
	text,
	where
} from "../harness/flow";
import { request, stamp, until, xrpc } from "../harness/net";
import { type Saved, savedBy, saveFor } from "../harness/services";
import { answerWith } from "../harness/shared";

const knotHost = new URL(config.knotUrl).host;
const invitePage = (code: (ctx: Ctx) => string) =>
	where("the invite page", (ctx) => `/invite?knot=${knotHost}&code=${code(ctx)}`);

const adminSecret = process.env.E2E_KNOT_ADMIN_SECRET ?? "super-strong-devonly-key";

const codes = new WeakMap<Ctx, string>();

const mintInviteCode = async (ctx: Ctx) => {
	const reply = await request(`${config.knotUrl}/xrpc/org.tangled.temp.server.createInviteCode`, {
		method: "POST",
		basic: `admin:${adminSecret}`
	});
	expect(reply.status, `the knot minted no invite code: ${JSON.stringify(reply.body)}`).toBe(200);
	codes.set(ctx, (reply.body as { code: string }).code);
};
const codeOf = (ctx: Ctx) => codes.get(ctx)!;

const isMember = async (did: string) => {
	for (let cursor = ""; ;) {
		const page = await getOk(
			xrpc(config.knotUrl, "sh.tangled.knot.listMembers", {
				subject: config.knotDid,
				limit: "1000",
				...(cursor ? { cursor } : {})
			})
		);
		if (page.items.some((item: { subject: string }) => item.subject === did)) return true;
		if (!page.cursor) return false;
		cursor = page.cursor;
	}
};

// the save is a pocket.putPreferences, not a record, and leaving before it's sent loses the knot
const saves = new WeakMap<Ctx, Promise<unknown>>();
const watchTheSave = async (ctx: Ctx) => {
	saves.set(
		ctx,
		ctx.page.waitForResponse((reply) => reply.url().includes("pocket.putPreferences"))
	);
};
const theSaveIsDone = (ctx: Ctx) => saves.get(ctx)!;

const becomesMember = (ctx: Ctx) =>
	until(`the knot should list ${ctx.actor.did} as a member`, 15_000, async () => {
		const member = await isMember(ctx.actor.did);
		return [member, member ? "it does" : "it does not"];
	});

flow("joining a knot from an invite link makes you a member and saves the knot")
	.actor("guest")
	.step("the knot mints an invite code", mintInviteCode)

	.open(invitePage(codeOf))
	.sees(heading(`Join ${knotHost}`))
	.joinedKnot()
	.step("watch for the page's save", watchTheSave)
	.click(button(`Join ${knotHost}`))
	.step("the knot lists the guest as a member", becomesMember)
	.step("the page has saved the knot", theSaveIsDone)

	.open(knots)
	.sees(text(knotHost));

flow("a joined knot says you are in")
	.actor("guest")
	.step("the knot mints an invite code", mintInviteCode)

	.open(invitePage(codeOf))
	.joinedKnot()
	.click(button(`Join ${knotHost}`))
	.step("the knot lists the guest as a member", becomesMember)
	.sees(text("You're in"))
	.sees(link("Your knots"));

const failSavedList = answerWith(
	/com\.bad-example\.pocket\.getPreferences/,
	500,
	"InternalServerError",
	"the e2e flow cut this read"
);
const restoreSavedList = (ctx: Ctx) => ctx.page.unroute(/com\.bad-example\.pocket\.getPreferences/);

const savedSpindle = "spindle.saved.example.test";
const addedKnot = "knot.added.example.test";

flow("adding a knot keeps the saved spindles when the saved list cannot be read")
	.actor("saver")
	.open(newSpindle)
	.fill(field("Spindle address"), savedSpindle)
	.click(button("Add"))
	.at(spindles)
	.sees(text(savedSpindle))

	.open(newKnot)
	.step("the saved list can't be read", failSavedList)
	.fill(field("Knot address"), addedKnot)
	.click(button("Add"))
	.at(knots)
	.step("the saved list can be read again", restoreSavedList)
	.reload()
	.sees(text(addedKnot))

	.open(spindles)
	.sees(target("the saved spindle", (tab) => tab.getByText(savedSpindle, { exact: true })));

const savedBecomes = (saved: (ctx: Ctx) => Saved) => async (ctx: Ctx) => {
	const want = saved(ctx);
	await until(
		`pocket should keep ${JSON.stringify(want)} for ${ctx.actor.handle}`,
		15_000,
		async () => {
			const has = await savedBy(ctx.actor);
			return [
				JSON.stringify(has) ===
					JSON.stringify({ knots: want.knots.sort(), spindles: want.spindles.sort() }),
				`it keeps ${JSON.stringify(has)}`
			];
		}
	);
};

// the row is the closest min-h-2xl div above the host text
const removeFor = (pick: Pick) =>
	target(`Remove on the row of the ${pick} host`, (tab, ctx) =>
		tab
			.getByText(named(pick)(ctx), { exact: true })
			.locator("xpath=ancestor::div[contains(@class, 'min-h-2xl')][1]")
			.getByRole("button", { name: "Remove", exact: true })
	);
const savedHost = (pick: Pick) =>
	target(`the saved ${pick} host`, (tab, ctx) =>
		tab.getByText(named(pick)(ctx), { exact: true })
	);

const hosts = new WeakMap<Ctx, { a: string; b: string; s: string }>();
const pickHosts = async (ctx: Ctx) => {
	const tag = stamp();
	hosts.set(ctx, {
		a: `a-${tag}.knot.e2e.test`,
		b: `b-${tag}.knot.e2e.test`,
		s: `s-${tag}.spindle.e2e.test`
	});
};
type Pick = "a" | "b" | "s";
const named = (pick: Pick) => (ctx: Ctx) => hosts.get(ctx)![pick];

flow("a knot saved in settings is offered when creating a repo")
	.actor("owner")
	.step("pick hosts", pickHosts)

	.open(newKnot)
	.fill(field("Knot address"), named("a"))
	.click(button("Add"))
	.at(knots)
	.sees(savedHost("a"))
	.step(
		"pocket keeps the knot",
		savedBecomes((ctx) => ({ knots: [named("a")(ctx)], spindles: [] }))
	)

	.open(page.newRepo)
	.sees(
		target("the saved knot among the choices", (tab, ctx) =>
			tab.getByRole("radio", { name: named("a")(ctx) })
		)
	);

flow("removing a saved knot keeps the other knot and the saved spindle")
	.actor("owner")
	.step("pick hosts", pickHosts)
	.step("two knots and a spindle are saved", (ctx) =>
		saveFor(ctx.actor, {
			knots: [named("a")(ctx), named("b")(ctx)],
			spindles: [named("s")(ctx)]
		})
	)

	.open(knots)
	.click(removeFor("a"))
	.sees(not(savedHost("a")))
	.step(
		"pocket keeps one knot and the spindle",
		savedBecomes((ctx) => ({ knots: [named("b")(ctx)], spindles: [named("s")(ctx)] }))
	)
	.reload()
	.sees(savedHost("b"))
	.sees(not(savedHost("a")));

flow("removing a saved spindle keeps the saved knot")
	.actor("owner")
	.step("pick hosts", pickHosts)
	.step("a knot and a spindle are saved", (ctx) =>
		saveFor(ctx.actor, { knots: [named("a")(ctx)], spindles: [named("s")(ctx)] })
	)

	.open(spindles)
	.click(removeFor("s"))
	.sees(text("No spindles saved yet"))
	.step(
		"pocket keeps the knot and no spindle",
		savedBecomes((ctx) => ({ knots: [named("a")(ctx)], spindles: [] }))
	)
	.reload()
	.sees(text("No spindles saved yet"))
	.open(knots)
	.sees(savedHost("a"));

const addKnotButton = button("Add");

flow("the add knot form is off until an address is typed and cancel saves nothing")
	.actor("owner")
	.step("pick hosts", pickHosts)

	.open(newKnot)
	.step("Add is off", async (ctx) => {
		await expect(addKnotButton.locate(ctx.page, ctx)).toBeDisabled();
	})
	.fill(field("Knot address"), named("a"))
	.step("Add is on, and is left alone", async (ctx) => {
		await expect(addKnotButton.locate(ctx.page, ctx)).toBeEnabled();
	})
	.click(link("Cancel"))
	.at(knots)
	.sees(text("No knots saved yet"))
	.step(
		"pocket keeps nothing",
		savedBecomes(() => ({ knots: [], spindles: [] }))
	);

flow("a knot typed with https and a path is saved as just its host")
	.actor("owner")
	.step("pick hosts", pickHosts)

	.open(newKnot)
	.fill(field("Knot address"), (ctx) => `https://${named("a")(ctx).toUpperCase()}/some/path`)
	.click(addKnotButton)
	.at(knots)
	.sees(savedHost("a"))
	.step(
		"pocket keeps the bare host",
		savedBecomes((ctx) => ({ knots: [named("a")(ctx)], spindles: [] }))
	);
