import { expect, test } from "@playwright/test";

import { pdsCall } from "../harness/api";
import { type Account, config } from "../harness/config";
import {
	alerts,
	bobbin,
	button,
	type Ctx,
	declarationId,
	exactLink,
	flow,
	hydrant,
	nameField,
	not,
	page,
	pds,
	placeholder,
	record,
	refusal,
	renameForm,
	saveButton,
	settingsAt,
	target,
	text,
	topic,
	topicChip,
	unique,
	unsaved,
	where
} from "../harness/flow";
import { headOf } from "../harness/git";
import { get, until, xrpc } from "../harness/net";
import { base, finished, manifestOf, saveFinishes, topicsOnKnot } from "../harness/shared";
import { type LegacyRepo } from "../harness/lexicons";

let renamedTo = "";
const renamedPath = (ctx: Ctx) => `/${ctx.actor.handle}/${renamedTo}`;
const repoName = (name: () => string) =>
	target("the repo's name in its header", (tab) =>
		tab.getByRole("link", { name: name(), exact: true }).first()
	);

flow("renaming a repo made today moves it to the new name")
	.actor("owner")
	.repo()
	.step("pick the new name", async (ctx) => {
		renamedTo = `${ctx.repo.name}-renamed`;
	})

	.open(renameForm)
	.fill(nameField, () => renamedTo)
	.click(button("Rename"))
	.step("the rename finishes on the new settings page", async (ctx) =>
		finished(
			ctx,
			"the rename did not finish",
			ctx.page.waitForURL(`${config.webUrl}${renamedPath(ctx)}/settings`, { timeout: 5000 })
		)
	)
	.open(where("the renamed repo", renamedPath))
	.sees(repoName(() => renamedTo))
	.step("the old name is gone", async (ctx) => {
		const old = await ctx.page.goto(`${config.webUrl}${ctx.repo.path}`);
		expect(old?.status()).toBe(404);
	})
	.step("the knot's manifest names the new repo", async (ctx) => {
		expect((await manifestOf(ctx)).declaration).toMatchObject({ slug: renamedTo });
	})
	.step("no service keeps the old declaration", async (ctx) => {
		const old = ctx.get(declarationId);
		await Promise.all([pds, hydrant, bobbin].map((hop) => hop.absent(old)));
	});

const blurb = unique("does one thing well");

flow("saving a description in the repo settings shows it on the repo page")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(placeholder("What this project is about"), blurb)
	.click(saveButton)
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the knot's manifest carries it", async (ctx) => {
		expect((await manifestOf(ctx)).description).toBe(blurb);
	})
	.open(page.repo)
	.reload()
	.sees(text(blurb));

const sites = settingsAt("sites");

const branchPicker = target("the default branch picker", (tab) =>
	tab.getByRole("button", { name: "Default branch", exact: true })
);
const branchOption = (name: string) =>
	target(`the option ${name}`, (tab) => tab.getByRole("option", { name, exact: true }));

flow("a branch pushed over git is offered in the default branch picker")
	.actor("owner")
	.repo()
	.push(base)
	.push({ "dev-only.txt": "only here\n" }, { branch: "feature/picker", base: "main" })
	.mirrored()

	.open(page.settings)
	.sees(branchPicker, "main")
	.click(branchPicker)
	.sees(branchOption("main"))
	.sees(branchOption("feature/picker"));

// the page makes the knot call itself, so the request is watched, not made
let defaultBranchCall: Promise<{ postDataJSON: () => any }> | undefined;
const watchDefaultBranchCall = async (ctx: Ctx) => {
	defaultBranchCall = ctx.page.waitForRequest(
		(request) =>
			request.method() === "POST" &&
			request.url().includes("sh.tangled.repo.setDefaultBranch")
	);
};

flow("changing the default branch in the repo settings moves the knot's head")
	.actor("owner")
	.repo()
	.push(base)
	.push({ "dev-only.txt": "only here\n" }, { branch: "develop", base: "main" })
	.mirrored()

	.open(page.settings)
	.click(branchPicker)
	.click(branchOption("develop"))
	.step("listen for the knot call", watchDefaultBranchCall)
	.click(saveButton)
	.step("the page asked the knot to make develop the default", async (ctx) => {
		expect((await defaultBranchCall!).postDataJSON()).toMatchObject({
			repo: ctx.repo.did,
			defaultBranch: "develop"
		});
	})
	// save stays lit until the mirror catches up, so only check for an error
	.step("the page shows no error", async (ctx) => {
		await expect(alerts.locate(ctx.page, ctx)).toHaveCount(0);
	})
	.step("the knot's head is develop", async (ctx) => {
		await until(`the knot should point HEAD at develop`, 20_000, async () => {
			const head = await headOf(ctx.actor, ctx.repo.did);
			return [head === "develop", `HEAD is ${head}`];
		});
	})
	.step("bobbin reports develop as the default", async (ctx) => {
		await until(
			`bobbin should report develop as the default of ${ctx.repo.did}`,
			60_000,
			async () => {
				const { status, body } = await get(
					xrpc(config.bobbinUrl, "org.tangled.temp.git.listBranches", {
						repo: ctx.repo.did,
						limit: "1"
					})
				);
				return [
					status === 200 && body.defaultBranch === "develop",
					`it said ${status} ${body?.defaultBranch}`
				];
			}
		);
	})
	.reload()
	.sees(branchPicker, "develop")
	.open(page.repo)
	.sees(exactLink("dev-only.txt"));

const liveTag = text("Live at");
const siteHeading = target("the Sites heading", (tab) =>
	tab.getByRole("heading", { name: "Sites", exact: true })
);
const directory = placeholder("/");
const directoryIs = (want: string) => async (ctx: Ctx) => {
	await expect(directory.locate(ctx.page, ctx)).toHaveValue(want);
};
const disableSwitch = target("the disable site switch", (tab) =>
	tab.getByRole("switch", { name: "Disable site", exact: true })
);

flow("a repo that never published a site doesn't say it is live")
	.actor("owner")
	.repo()
	.open(sites)
	.sees(siteHeading)
	.sees(not(liveTag))
	.sees(text("No deploys yet."));

flow("publishing a site from a directory keeps the directory after a reload")
	.actor("owner")
	.repo()
	.push(base)
	.open(sites)
	.fill(directory, "/docs")
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.reload()
	.step("the directory is still /docs", directoryIs("/docs"));

flow("disabling a site takes it off the air and stays off after a reload")
	.actor("owner")
	.repo()
	.push(base)
	.open(sites)
	.sees(disableSwitch)
	.click(disableSwitch)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.reload()
	.step("the switch is still on", async (ctx) => {
		await expect(disableSwitch.locate(ctx.page, ctx)).toBeChecked();
	})
	.sees(not(liveTag));

let firstName = "";

flow("renaming a repo to a name the owner already has is refused")
	.actor("owner")
	.repo()
	.step("remember the first repo", async (ctx) => {
		firstName = ctx.repo.name;
	})
	.repo()

	.open(renameForm)
	.fill(nameField, () => firstName)
	.click(button("Rename"))
	.step("the form says the name is taken", (ctx) =>
		finished(
			ctx,
			"the form did not refuse the name",
			expect(refusal(/already/i).locate(ctx.page, ctx)).toBeVisible()
		)
	)
	.at(renameForm);

// the knot won't delete a repo while this record exists, so afterEach clears it
const legacyRecords: { who: Account; name: string }[] = [];
test.afterEach(async () => {
	for (const { who, name } of legacyRecords.splice(0)) {
		await pdsCall(who, "com.atproto.repo.deleteRecord", {
			collection: "sh.tangled.repo",
			rkey: name
		}).catch(() => {});
	}
});

const noTopics = async (ctx: Ctx) => expect(await topicsOnKnot(ctx)).toEqual([]);

const savedTopic = async (ctx: Ctx) => {
	legacyRecords.push({ who: ctx.actor, name: ctx.repo.name });
	await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
		collection: "sh.tangled.repo",
		rkey: ctx.repo.name,
		record: {
			$type: "sh.tangled.repo",
			name: ctx.repo.name,
			knot: new URL(config.knotUrl).host,
			topics: [topic],
			createdAt: new Date().toISOString()
		} satisfies LegacyRepo
	});
};

flow("removing a topic that was already saved")
	.actor("owner")
	.repo()
	.step("the account has the repo saved with a topic", savedTopic)

	.open(page.settings)
	.sees(topicChip)
	.click(button(`Remove ${topic}`))
	.click(saveButton)
	.sees(not(unsaved))
	.step("the knot's manifest has no topics", noTopics)
	.reload()
	.sees(not(topicChip));

const resetSettings = target("the reset button", (tab) =>
	tab.getByRole("button", { name: "Reset", exact: true }).first()
);

flow("adding a topic in the settings and removing it again")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(placeholder("Add a topic"), topic)
	.press("Enter")
	.sees(topicChip)
	.click(saveButton)
	.sees(not(unsaved))
	.step("the knot's manifest lists the topic", async (ctx) =>
		expect(await topicsOnKnot(ctx)).toEqual([topic])
	)
	.reload()
	.sees(topicChip)

	.click(button(`Remove ${topic}`))
	.click(saveButton)
	.sees(not(unsaved))
	.step("the knot's manifest has no topics", noTopics)
	.reload()
	.sees(not(topicChip));

const legacyRepo = record("sh.tangled.repo");

flow("resetting an unsaved topic in the settings writes nothing")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(placeholder("Add a topic"), topic)
	.press("Enter")
	.sees(topicChip)
	.sees(unsaved)
	.click(resetSettings)
	.sendsNothing(legacyRepo)
	.sees(not(topicChip))
	.sees(not(unsaved))
	.reload()
	.sees(not(topicChip))
	.step("the knot's manifest has no topics", noTopics);
