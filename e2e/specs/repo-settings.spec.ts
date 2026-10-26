import { expect } from "@playwright/test";

import { editCob, sites as sitesApi } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	button,
	component,
	type Ctx,
	exactLink,
	flow,
	hydrant,
	knot,
	manifestId,
	not,
	page,
	placeholder,
	renameForm,
	saveButton,
	settingsAt,
	target,
	text,
	testid,
	through,
	topic,
	topicChip,
	unique,
	unsaved,
	where,
	within
} from "../harness/flow";
import { headOf } from "../harness/git";
import { get, selfUri, until, xrpc } from "../harness/net";
import {
	base,
	finished,
	manifestOf,
	renamesTo,
	saveFinishes,
	topicsOnKnot
} from "../harness/shared";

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
	.use(renamesTo(() => renamedTo))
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
		expect((await manifestOf(ctx)).declaration).toMatchObject({ name: renamedTo });
	});

const blurb = unique("does one thing well");

flow("saving a description in the repo settings shows it on the repo page")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(testid("formDescription"), blurb)
	.click(saveButton)
	.trace(manifestId, through(knot, hydrant, bobbin))
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the knot's manifest carries it", async (ctx) => {
		expect((await manifestOf(ctx)).description).toBe(blurb);
	})
	.open(page.repo)
	.reload()
	.sees(within(testid("repoDescription"), text(blurb)));

const sites = settingsAt("sites");

const branchPicker = within(testid("formDefaultBranch"), testid("trigger"));
const branchOption = (name: string) => testid("option", { value: name });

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

flow("changing the default branch in the repo settings moves the knot's head")
	.actor("owner")
	.repo()
	.push(base)
	.push({ "dev-only.txt": "only here\n" }, { branch: "develop", base: "main" })
	.mirrored()

	.open(page.settings)
	.click(branchPicker)
	.click(branchOption("develop"))
	.click(saveButton)
	.sendsNothing(manifestId)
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

const liveTag = testid("siteLiveTag");
const siteHeading = testid("settingsHeaderTitle");
const directory = testid("formDirectory");
const directoryIs = (want: string) => async (ctx: Ctx) => {
	await expect(directory.locate(ctx.page, ctx)).toHaveValue(want);
};
const disableButton = testid("confirmDisable");
const disableForGood = testid("disableSite");

// a site needs a claimed domain before the panel offers anything to save
const siteDomain = (ctx: Ctx) => `${ctx.actor.name}.${config.sitesDomain}`;
const claimDomain = (ctx: Ctx) => sitesApi.claim(ctx.actor, siteDomain(ctx));
const indexSite = target("the index site option", (tab) =>
	tab.getByRole("radio", { name: "Index site" })
);
const subpathSite = target("the sub-path site option", (tab) =>
	tab.getByRole("radio", { name: "Sub-path site" })
);
const servedAt = (at: (ctx: Ctx) => string, want: number, body?: string) => async (ctx: Ctx) => {
	const url = `https://${siteDomain(ctx)}/${at(ctx)}`;
	await until(
		`${url} should answer ${want}${body ? ` with ${JSON.stringify(body)}` : ""}`,
		90_000,
		async () => {
			const reply = await get(url);
			const done = reply.status === want && (body === undefined || reply.body === body);
			return [done, `it said ${reply.status} ${JSON.stringify(reply.body).slice(0, 80)}`];
		}
	);
};
const served = (path: string, want: number, body?: string) =>
	servedAt((ctx) => `${ctx.repo.name}/${path}`, want, body);
const servedAtRoot = (path: string, want: number, body?: string) =>
	servedAt(() => path, want, body);

flow("a repo that never published a site doesn't say it is live")
	.actor("owner")
	.repo()
	.open(sites)
	.sees(siteHeading)
	.sees(not(liveTag))
	.sees(testid("settingsEmpty"));

flow("publishing a site from a directory serves that directory and keeps it after a reload")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "the root\n", "docs/index.html": "the docs\n" })
	.open(sites)
	.fill(directory, "/docs")
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the site serves the docs index.html", served("index.html", 200, "the docs\n"))
	.reload()
	.step("the directory is still /docs", directoryIs("/docs"))
	.sees(liveTag)
	.step("the sites worker keeps /docs", async (ctx) => {
		expect(await sitesApi.config(ctx.actor, ctx.repo.did)).toMatchObject({ dir: "/docs" });
	});

flow("a published site serves what was pushed and follows the next push")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "first\n" })
	.open(sites)
	// an unconfigured repo can save its prefilled branch, which is what publishes it
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the site serves the first index.html", served("index.html", 200, "first\n"))
	.push({ "index.html": "second\n" })
	.step("the push redeploys the site", served("index.html", 200, "second\n"));

flow("a published site serves files whose names have spaces or non-ascii characters")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "home\n", "sp ace.txt": "a space\n", "ü.txt": "an umlaut\n" })
	.open(sites)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the site serves index.html", served("index.html", 200, "home\n"))
	.step("the site serves sp ace.txt", served(encodeURIComponent("sp ace.txt"), 200, "a space\n"))
	.step("the site serves ü.txt", served(encodeURIComponent("ü.txt"), 200, "an umlaut\n"));

flow("a second repo can't take the index site another repo holds")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "first\n" })
	.open(sites)
	.click(indexSite)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the first repo is the index site", servedAtRoot("index.html", 200, "first\n"))
	.repo()
	.push({ "index.html": "second\n" })
	.open(sites)
	.click(indexSite)
	.click(saveButton)
	.sees(text(/already the index site/))
	.step("the first repo is still the index site", servedAtRoot("index.html", 200, "first\n"));

flow("the index site's repo can move to a sub-path and back")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "home\n" })
	.open(sites)
	.click(indexSite)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the domain root serves it", servedAtRoot("index.html", 200, "home\n"))
	.click(subpathSite)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("it moves under its name", served("index.html", 200, "home\n"))
	.step("the domain root has no site", servedAtRoot("index.html", 404))
	.click(indexSite)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the domain root serves it again", servedAtRoot("index.html", 200, "home\n"));

flow("a site config that names the repo something else is refused")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "home\n" })
	.step("saving it under another name is refused", async (ctx) => {
		const reply = await sitesApi.saveReply(ctx.actor, {
			repoDid: ctx.repo.did,
			name: "not-the-name",
			rkey: ctx.repo.name,
			knot: new URL(config.knotUrl).host,
			branch: ctx.repo.defaultBranch,
			dir: "/"
		});
		expect(reply).toMatchObject({ status: 409, body: { error: "RepoIdentityMismatch" } });
	});

flow("a deploy from a missing directory says which directory, not where sitesd unpacked it")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "home\n" })
	.open(sites)
	.fill(directory, "/does/not/exist")
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the deploy fails", async (ctx) => {
		await until("the deploy history should record a failure", 90_000, async () => {
			const deploys = await sitesApi.history(ctx.actor, ctx.repo.did);
			return [deploys[0]?.status === "failure", `it has ${JSON.stringify(deploys)}`];
		});
	})
	.reload()
	.sees(text('deploy directory "/does/not/exist" does not exist'));

const accountSites = where("the account's sites settings", () => "/settings/sites");

flow("the sites service's own label can't be claimed as a domain")
	.actor("owner")
	.open(accountSites)
	.fill(placeholder("floo"), "sites")
	.click(button("Claim"))
	.sees(text(/reserved subdomain/))
	.sees(testid("settingsEmpty"));

flow("disabling a site takes it off the air and stays off after a reload")
	.actor("owner")
	.repo()
	.step("claim a sites domain", claimDomain)
	.push({ "index.html": "on air\n" })
	.open(sites)
	.click(saveButton)
	.step("the save bar has nothing left to save", saveFinishes)
	.step("the site is up", served("index.html", 200, "on air\n"))
	.click(disableButton)
	.click(disableForGood)
	// the disable only goes out after a token mint, so reloading straight away can cancel it
	.sees(not(liveTag))
	.reload()
	.sees(not(liveTag))
	.step("the site is gone", served("index.html", 404));

let firstName = "";

flow("renaming a repo to a name the owner already has is refused")
	.actor("owner")
	.repo()
	.step("remember the first repo", async (ctx) => {
		firstName = ctx.repo.name;
	})
	.repo()

	.open(renameForm)
	.fill(testid("name"), () => firstName)
	.click(testid("rename"))
	.step("the form says the name is taken", (ctx) =>
		finished(
			ctx,
			"the form did not refuse the name",
			expect(testid("errorAlert").locate(ctx.page, ctx)).toBeVisible()
		)
	)
	.at(renameForm);

const noTopics = async (ctx: Ctx) => expect(await topicsOnKnot(ctx)).toEqual([]);

const savedTopic = async (ctx: Ctx) => {
	const reply = await editCob(
		ctx.actor,
		selfUri(ctx.repo.did, manifestId.nsid),
		"save a topic on",
		(manifest) => ({ ...manifest, topics: [topic] })
	);
	expect(reply.status, `saving the topic answered ${JSON.stringify(reply.body)}`).toBe(200);
	ctx.set(manifestId, reply.body);
};

flow("removing a topic that was already saved")
	.actor("owner")
	.repo()
	.step("the account has the repo saved with a topic", savedTopic)

	.open(page.settings)
	.sees(topicChip)
	.click(testid("removeAt"))
	.click(saveButton)
	.trace(manifestId, through(knot, hydrant, bobbin))
	.sees(not(unsaved))
	.step("the knot's manifest has no topics", noTopics)
	.reload()
	.sees(not(topicChip));

const resetSettings = within(component("SettingsHeader"), testid("reset"));

flow("adding a topic in the settings and removing it again")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(testid("topics"), topic)
	.press("Enter")
	.sees(topicChip)
	.click(saveButton)
	.trace(manifestId, through(knot, hydrant, bobbin))
	.sees(not(unsaved))
	.step("the knot's manifest lists the topic", async (ctx) =>
		expect(await topicsOnKnot(ctx)).toEqual([topic])
	)
	.reload()
	.sees(topicChip)

	.click(testid("removeAt"))
	.click(saveButton)
	.trace(manifestId, through(knot, hydrant, bobbin))
	.sees(not(unsaved))
	.step("the knot's manifest has no topics", noTopics)
	.reload()
	.sees(not(topicChip));

flow("resetting an unsaved topic in the settings writes nothing")
	.actor("owner")
	.repo()

	.open(page.settings)
	.fill(testid("topics"), topic)
	.press("Enter")
	.sees(topicChip)
	.sees(unsaved)
	.click(resetSettings)
	.sendsNothing(manifestId)
	.sees(not(topicChip))
	.sees(not(unsaved))
	.reload()
	.sees(not(topicChip))
	.step("the knot's manifest has no topics", noTopics);
