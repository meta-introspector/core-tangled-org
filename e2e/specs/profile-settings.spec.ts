import { expect } from "@playwright/test";

import { getOk, pdsCall } from "../harness/api";
import {
	bobbin,
	component,
	type Ctx,
	type Flow,
	flow,
	hydrant,
	not,
	page,
	pds,
	profileId,
	profileSettings,
	saveButton,
	target,
	testid,
	through,
	within,
	type Repo
} from "../harness/flow";
import { pdsRecordUrl } from "../harness/shared";
import { type Profile } from "../harness/lexicons";

const profileOnPds = async (ctx: Ctx) =>
	(await getOk(pdsRecordUrl(ctx.actor.did, profileId.nsid, "self"))).value as Profile;

const writeProfile = (record: Omit<Profile, "$type">) => async (ctx: Ctx) => {
	const written = await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
		collection: profileId.nsid,
		rkey: "self",
		record: { $type: profileId.nsid, ...record }
	});
	await bobbin.indexed(written);
};

const linkRow = (index: number) => testid("formLink", { index });

const valueOf = (what: ReturnType<typeof testid>, expected: string) => async (ctx: Ctx) => {
	await expect(what.locate(ctx.page, ctx)).toHaveValue(expected);
};

// a cleared row only closes on blur
const blur = (flow: Flow) => flow.press("Tab");

flow("the social links show the filled ones and one empty row, and a cleared row closes up")
	.actor("owner")
	.step("a profile with one link", writeProfile({ links: ["https://example.com/one"] }))

	.open(profileSettings)
	.sees(linkRow(0))
	.sees(linkRow(1))
	.sees(not(linkRow(2)))
	.step("the first row holds the saved link and the next one is empty", async (ctx) => {
		await valueOf(linkRow(0), "https://example.com/one")(ctx);
		await valueOf(linkRow(1), "")(ctx);
	})

	.fill(linkRow(1), "two.example.org")
	.sees(linkRow(2))
	.sees(not(linkRow(3)))

	.fill(linkRow(0), "")
	.use(blur)
	.step("the second link took the first row's place", valueOf(linkRow(0), "two.example.org"))
	.sees(linkRow(1))
	.sees(not(linkRow(2)))

	.fill(linkRow(1), "https://example.net/three")
	.sees(linkRow(2))
	.click(saveButton)
	.sends(
		profileId,
		pds,
		{ record: { links: ["https://two.example.org/", "https://example.net/three"] } },
		"put"
	)
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the links in order and writes no empty one", async (ctx) => {
		expect((await profileOnPds(ctx)).links).toEqual([
			"https://two.example.org/",
			"https://example.net/three"
		]);
	})
	.reload()
	.sees(linkRow(2))
	.sees(not(linkRow(3)))
	.step("the form shows the two saved links", async (ctx) => {
		await valueOf(linkRow(0), "https://two.example.org/")(ctx);
		await valueOf(linkRow(1), "https://example.net/three")(ctx);
		await valueOf(linkRow(2), "")(ctx);
	});

const made = new WeakMap<Ctx, Repo[]>();
const keep = async (ctx: Ctx) => {
	made.set(ctx, [...(made.get(ctx) ?? []), ctx.repo]);
};
const nth = (ctx: Ctx, index: number) => made.get(ctx)![index];

const picker = testid("pinPicker");
const pickerTrigger = within(picker, testid("trigger"));
const card = (index: number) =>
	target(`the pinned card of repo ${index + 1}`, (tab, ctx) =>
		testid("pinnedRepo", { key: nth(ctx, index).did }).locate(tab, ctx)
	);
const optionFor = (index: number) =>
	target(`the picker option for repo ${index + 1}`, (tab, ctx) =>
		within(picker, testid("option", { value: nth(ctx, index).did })).locate(tab, ctx)
	);
const gripOf = (index: number) => within(card(index), testid("reorder"));

const pin = (index: number) => (flow: Flow) =>
	flow.click(pickerTrigger).click(optionFor(index)).sees(card(index));

const listed = async (ctx: Ctx) => {
	const keys = await ctx.page
		.locator('[data-testid="pinnedRepo"]')
		.evaluateAll((items) => items.map((item) => item.getAttribute("data-key")));
	return keys.map((key) => made.get(ctx)!.findIndex((repo) => repo.did === key));
};

const listsInOrder = (expected: number[]) => async (ctx: Ctx) => {
	await expect.poll(() => listed(ctx)).toEqual(expected);
};

const focusGrip = (index: number) => async (ctx: Ctx) => {
	await gripOf(index).locate(ctx.page, ctx).focus();
};

// the cards sit in a grid, so the drop goes to the card nearest the pointer
const dragOnto = (index: number, over: number) => async (ctx: Ctx) => {
	const grip = await gripOf(index).locate(ctx.page, ctx).boundingBox();
	const onto = await card(over).locate(ctx.page, ctx).boundingBox();
	if (!grip || !onto) throw new Error("the grip or the card to drag onto is not on the page");
	const { mouse } = ctx.page;
	await mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
	await mouse.down();
	await mouse.move(onto.x + onto.width / 2, onto.y + onto.height / 2, { steps: 12 });
	await mouse.up();
};

const shownOnProfile = (ctx: Ctx) =>
	component("PinnedRepositories")
		.locate(ctx.page, ctx)
		.locator("a")
		.evaluateAll((links) => links.map((link) => link.getAttribute("href")))
		.then((hrefs) => [
			...new Set(
				hrefs.flatMap((href) => {
					const index = made.get(ctx)!.findIndex((repo) => repo.path === href);
					return index === -1 ? [] : [index];
				})
			)
		]);

flow("repositories are pinned from the picker, reordered with the keyboard and a drag, and saved")
	.actor("owner")
	.repo()
	.step("remember the first repo", keep)
	.repo()
	.step("remember the second repo", keep)
	.repo()
	.step("remember the third repo", keep)

	.open(profileSettings)
	.use(pin(0))
	.use(pin(1))
	.use(pin(2))
	.step("they are listed in the order they were picked", listsInOrder([0, 1, 2]))

	.step("focus the third repo's grip", focusGrip(2))
	.press("ArrowUp")
	.step("the third repo moved up one", listsInOrder([0, 2, 1]))

	.step("drag the second repo's grip onto the first card", dragOnto(1, 0))
	.step("the second repo is first", listsInOrder([1, 0, 2]))

	.click(within(card(0), testid("unpin")))
	.sees(not(card(0)))
	.step("the first repo is no longer listed", listsInOrder([1, 2]))

	.click(saveButton)
	.sends(
		profileId,
		pds,
		(ctx) => ({ record: { pinnedRepositories: [nth(ctx, 1).did, nth(ctx, 2).did] } }),
		"put"
	)
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the repo dids in the saved order", async (ctx) => {
		expect((await profileOnPds(ctx)).pinnedRepositories).toEqual([
			nth(ctx, 1).did,
			nth(ctx, 2).did
		]);
	})

	.reload()
	.step("the editor lists the saved pins in order", listsInOrder([1, 2]))
	.open(page.profile)
	.sees(component("PinnedRepositories"))
	.step("the profile shows the pinned repos in that order", async (ctx) => {
		await expect.poll(() => shownOnProfile(ctx)).toEqual([1, 2]);
	});

const startEditing = within(component("UserProfileChrome"), testid("startEditing"));
const saveProfile = within(component("UserProfileChrome"), testid("submit"));

flow("repositories are pinned, reordered and unpinned in place on the profile page, and saved")
	.actor("owner")
	.repo()
	.step("remember the first repo", keep)
	.repo()
	.step("remember the second repo", keep)
	.repo()
	.step("remember the third repo", keep)

	.open(page.profile)
	.sees(component("PinnedRepositories"))
	.click(startEditing)
	.sees(within(component("PinnedRepositories"), picker))
	.use(pin(0))
	.use(pin(1))
	.use(pin(2))
	.step("they are listed in the order they were picked", listsInOrder([0, 1, 2]))

	.step("focus the third repo's grip", focusGrip(2))
	.press("ArrowLeft")
	.step("the third repo moved back one", listsInOrder([0, 2, 1]))

	.step("drag the second repo's grip onto the first card", dragOnto(1, 0))
	.step("the second repo is first", listsInOrder([1, 0, 2]))

	.click(within(card(0), testid("unpin")))
	.sees(not(card(0)))
	.step("the first repo is no longer listed", listsInOrder([1, 2]))

	.click(saveProfile)
	.sends(
		profileId,
		pds,
		(ctx) => ({ record: { pinnedRepositories: [nth(ctx, 1).did, nth(ctx, 2).did] } }),
		"put"
	)
	.trace(profileId, through(pds, hydrant, bobbin))
	.step("the pds keeps the repo dids in the saved order", async (ctx) => {
		expect((await profileOnPds(ctx)).pinnedRepositories).toEqual([
			nth(ctx, 1).did,
			nth(ctx, 2).did
		]);
	})
	.sees(not(picker))
	.step("the profile shows the saved pins in order without a reload", async (ctx) => {
		await expect.poll(() => shownOnProfile(ctx)).toEqual([1, 2]);
	})
	.reload()
	.step("and still does after one", async (ctx) => {
		await expect.poll(() => shownOnProfile(ctx)).toEqual([1, 2]);
	});

// valid dids with no repo behind them, so filling the picker needs no repos
const strangers = [..."abcdef"].map((letter) => `did:plc:${letter.repeat(24)}` as const);

flow("the picker goes away once six repositories are pinned")
	.actor("owner")
	.step("a profile with six pins", writeProfile({ pinnedRepositories: strangers }))

	.open(profileSettings)
	.sees(testid("pinnedRepo", { key: strangers[5] }))
	.step("six cards are listed", async (ctx) => {
		await expect(testid("pinnedRepo").locate(ctx.page, ctx)).toHaveCount(6);
	})
	.sees(not(picker))
	.click(within(testid("pinnedRepo", { key: strangers[0] }), testid("unpin")))
	.sees(picker)
	.step("unpinning one brings the picker back", async (ctx) => {
		await expect(pickerTrigger.locate(ctx.page, ctx)).toBeEnabled();
	});

const sideBySide = async (ctx: Ctx) => {
	const bio = await testid("formDescription").locate(ctx.page, ctx).boundingBox();
	const location = await testid("formLocation").locate(ctx.page, ctx).boundingBox();
	if (!bio || !location) throw new Error("the bio or the location field is not on the page");
	return { bio, location };
};

const sizeOfWindow = (width: number, height: number) => async (ctx: Ctx) => {
	await ctx.page.setViewportSize({ width, height });
};

flow(
	"the profile settings put the bio beside the other fields on a wide window and stack them on a narrow one"
)
	.actor("owner")

	.open(profileSettings)
	.sees(testid("formDescription"))
	.step("a wide window", sizeOfWindow(1200, 900))
	.step("the bio sits left of the location and the links", async (ctx) => {
		await expect
			.poll(async () => {
				const { bio, location } = await sideBySide(ctx);
				return bio.x + bio.width <= location.x;
			})
			.toBe(true);
	})
	.step("a narrow window", sizeOfWindow(390, 900))
	.step("the location and the links are under the bio", async (ctx) => {
		await expect
			.poll(async () => {
				const { bio, location } = await sideBySide(ctx);
				return location.y >= bio.y + bio.height;
			})
			.toBe(true);
	});
