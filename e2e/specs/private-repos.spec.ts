import { expect, test, type Response } from "@playwright/test";

import { config, seeded } from "../harness/config";
import {
	bobbin,
	branchesTab,
	commentId,
	type Ctx,
	discussion,
	exactLink,
	type Flow,
	flow,
	link,
	not,
	page,
	pds,
	pullId,
	rkeyOf,
	target,
	testid,
	text,
	through,
	ticketId,
	where,
	type Where,
	within
} from "../harness/flow";
import { stamp, type Reply } from "../harness/net";
import {
	bobbinLetsIn,
	mintReadToken,
	opensPrivatePull,
	ownsPrivateRepo,
	spindleReadTokens
} from "../harness/private";
import { spindle } from "../harness/services";
import {
	addsCollaborator,
	finishedRunOf,
	finishedWorkflow,
	forgetTheLogin,
	loggedCommand,
	mergesThrough,
	pipelinesPage,
	pushedPipeline,
	recall,
	reloadsUntil,
	remember,
	removesCollaborator,
	succeeds,
	workflow,
	workflowPath
} from "../harness/shared";
import { currentDidCookie } from "../harness/signin";

const contents = "only the owner reads this\n";
const tag = "v1.0";
const issueTitle = "an issue only the owner can see";
const pullBranch = "only-hers";
const pullFile = "e2e/only-hers.txt";
const pullChange = "a change only she can see\n";
const pullTitle = "a pull only the owner can see";
const collaboratorsNote = "a note only the people on the repo can read";

// none of these are in a visited url because 404 pages echo the path
const hiddenWords = [
	contents.trim(),
	issueTitle,
	pullTitle,
	pullChange.trim(),
	pullFile,
	collaboratorsNote
];

const WEB_VIEWER = "__Host-tangled.viewer";
const BOBBIN_VIEWER = "__Host-tangled.api.viewer";
const WEEK = 7 * 24 * 60 * 60;

const commitsTab = where("the commit log", (ctx) => `${ctx.repo.path}/commits/main`);
const tagsTab = where("the tags tab", (ctx) => `${ctx.repo.path}/tags`);
const blob = where("the file's page", (ctx) => `${ctx.repo.path}/blob/main/secret.txt`);
const raw = where("the file's raw link", (ctx) => `${ctx.repo.path}/raw/main/secret.txt`);
const issuesSearched = where("a search of the issues", (ctx) => `${ctx.repo.path}/issues?q=owner`);
const permalink = where("the repo's did permalink", (ctx) => `/${ctx.repo.did}`);
const compare = where("the compare page", (ctx) => `${ctx.repo.path}/compare/main...${pullBranch}`);
const patch = where(
	"the pull's patch",
	(ctx) => `${ctx.repo.path}/pulls/${rkeyOf(ctx, pullId)}/latest.patch`
);
const merged = where("the pull's file on main", (ctx) => `${ctx.repo.path}/blob/main/${pullFile}`);
const pullsTab = target("the pulls tab", (tab) =>
	tab
		.getByRole("navigation", { name: "repository sections" })
		.getByRole("link", { name: /^pulls/i })
);

const actorMenu = target("the account menu", (tab, ctx) =>
	tab.getByRole("banner").getByRole("button", { name: ctx.actor.handle })
);
const notFound = testid("errorTitle", { status: "404" });
const commitLink = target("the link to the pushed commit", (tab, ctx) =>
	tab.locator(`main a[href$="/commit/${ctx.repo.heads.main}"]`).filter({ visible: true }).first()
);

const viewerCookies = async (ctx: Ctx) =>
	(await ctx.page.context().cookies([config.webUrl, `${config.bobbinUrl}/xrpc/`])).filter(
		(cookie) => cookie.name === WEB_VIEWER || cookie.name === BOBBIN_VIEWER
	);

const holdsViewerCookies = async (ctx: Ctx) => {
	await expect
		.poll(async () => (await viewerCookies(ctx)).map((cookie) => cookie.name).sort(), {
			timeout: 15_000
		})
		.toEqual([BOBBIN_VIEWER, WEB_VIEWER]);
	const hosts = {
		[WEB_VIEWER]: new URL(config.webUrl).hostname,
		[BOBBIN_VIEWER]: new URL(config.bobbinUrl).hostname
	};
	for (const cookie of await viewerCookies(ctx)) {
		expect(cookie, cookie.name).toMatchObject({
			domain: hosts[cookie.name as keyof typeof hosts],
			path: "/",
			httpOnly: true,
			secure: true,
			sameSite: "Lax"
		});
		const left = cookie.expires - Date.now() / 1000;
		expect(left, `${cookie.name} should last about a week`).toBeGreaterThan(WEEK - 3600);
		expect(left, `${cookie.name} should last about a week`).toBeLessThanOrEqual(WEEK + 60);
	}
	const names = (await ctx.page.context().cookies(config.webUrl)).map((cookie) => cookie.name);
	expect(names).toContain(currentDidCookie);
	expect(names).not.toContain("tangled.currentDid");
};

const dropsViewerCookies = async (ctx: Ctx) =>
	expect.poll(async () => viewerCookies(ctx), { timeout: 15_000 }).toEqual([]);

const answers = (status: number, at: Where) => async (ctx: Ctx) => {
	const response = await ctx.page.goto(at.path(ctx));
	expect(response?.status(), `${at.describe} should answer ${status}`).toBe(status);
	return response!;
};

const rendersPrivately = (at: Where) => async (ctx: Ctx) => {
	const response = await answers(200, at)(ctx);
	expect(response.headers()["cache-control"]).toBe("private, no-store");
};

const browsesTo = (at: Where, nsid: string) => async (ctx: Ctx) => {
	const href = at.path(ctx);
	const read = ctx.page.waitForResponse((response) =>
		response.url().startsWith(`${config.bobbinUrl}/xrpc/${nsid}`)
	);
	await ctx.page.locator(`a[href="${href}"]`).filter({ visible: true }).first().click();
	const response = await read;
	expect(response.status(), `the browser's ${nsid} should find the repo`).toBe(200);
	expect(await response.request().headerValue("cookie")).toContain(`${BOBBIN_VIEWER}=`);
	await expect(ctx.page).toHaveURL(`${config.webUrl}${href}`);
};

const bobbinRaw = new WeakMap<Ctx, string>();

const opensRaw = async (ctx: Ctx) => {
	const [tab] = await Promise.all([
		ctx.page.context().waitForEvent("page"),
		testid("rawHref").locate(ctx.page, ctx).first().click()
	]);
	await tab.waitForLoadState();
	expect(new URL(tab.url()).origin, "the raw link should land on bobbin").toBe(config.bobbinUrl);
	await expect(tab.locator("body")).toContainText(contents.trim());
	bobbinRaw.set(ctx, tab.url());
	await tab.close();
};

const typesBobbinRaw = (words: string | RegExp) => async (ctx: Ctx) => {
	const url = bobbinRaw.get(ctx);
	if (!url) throw new Error("nobody opened the raw link yet");
	await ctx.page.goto(url);
	await expect(ctx.page.locator("body")).toContainText(words);
};

const namesNone = async (ctx: Ctx, response: Response, words: string[]) => {
	const pages = {
		"the server's html": await response.text(),
		"the page": await ctx.page.content()
	};
	for (const [which, html] of Object.entries(pages))
		for (const word of words)
			expect(html, `${which} should not name ${word}`).not.toContain(word);
};

const missing = (at: Where) => async (ctx: Ctx) =>
	namesNone(ctx, await answers(404, at)(ctx), hiddenWords);

// a repo did is public in plc and renders like any non-tangled did
const namesNothing = async (ctx: Ctx) => {
	const response = await ctx.page.goto(permalink.path(ctx));
	expect(ctx.page.url(), "the permalink should not redirect").toBe(
		`${config.webUrl}${permalink.path(ctx)}`
	);
	await namesNone(ctx, response!, [...hiddenWords, ctx.repo.name, "secret.txt", pullBranch]);
};

const countsOnePull = async (ctx: Ctx) => {
	await expect(pullsTab.locate(ctx.page, ctx)).toHaveAccessibleName(/^pulls\s*1$/i, {
		timeout: 10_000
	});
	await expect(testid("segment", { segment: "open" }).locate(ctx.page, ctx)).toHaveText(
		/^\s*1\s*open\s*$/i,
		{ timeout: 10_000 }
	);
	await expect(testid("ticketRow").locate(ctx.page, ctx)).toHaveCount(1);
};

const patchIsTheChange = async (ctx: Ctx) => {
	const served = await ctx.page.request.get(new URL(patch.path(ctx), config.webUrl).toString());
	expect(served.status(), `${patch.describe} should answer 200`).toBe(200);
	expect(await served.text()).toContain(`+${pullChange.trim()}`);
};

const readsItAll = (flow: Flow) =>
	flow
		.step("the repo page renders privately", rendersPrivately(page.repo))
		.sees(link("secret.txt"))
		.sees(not(testid("star")))
		.sees(not(testid("watch")))

		.step(
			"the branches tab reads bobbin from the reader's browser",
			browsesTo(branchesTab, "org.tangled.temp.git.listBranches")
		)
		.sees(exactLink("main"))
		.open(page.repo)
		.step(
			"the commit log reads bobbin from the reader's browser",
			browsesTo(commitsTab, "org.tangled.temp.git.listCommits")
		)
		.sees(commitLink)
		.open(page.repo)
		.step(
			"the tags tab reads bobbin from the reader's browser",
			browsesTo(tagsTab, "org.tangled.temp.git.listTags")
		)
		.sees(exactLink(tag))

		.step("the issues list renders privately", rendersPrivately(page.issues))
		.sees(link(issueTitle))
		.step("the issue renders privately", rendersPrivately(page.issue(ticketId)))
		.sees(within(testid("ticketTitle"), text(issueTitle)))
		.sees(not(testid("toggleSubscription")))
		.step("a search of the issues renders privately", rendersPrivately(issuesSearched))
		.sees(link(issueTitle))
		.open(permalink)
		.at(page.repo)
		.sees(link("secret.txt"))

		.click(link("secret.txt"))
		.at(blob)
		.step("the raw link opens the file on bobbin", opensRaw)
		.step("bobbin's own raw url opens it too", typesBobbinRaw(contents.trim()))

		.step("the pulls list renders privately", rendersPrivately(page.pulls))
		.sees(link(pullTitle))
		.step("the tab, the open count and the list agree on one pull", countsOnePull)
		.step("the pull renders privately", rendersPrivately(page.pull(pullId)))
		.sees(testid("diffFileName", { path: pullFile }))
		.sees(not(text("Could not load versions.")))
		.sees(not(testid("toggleSubscription")))
		.step("the pull's patch is the branch's change", patchIsTheChange);

const findsNothing = (flow: Flow) =>
	[
		page.repo,
		page.issues,
		page.issue(ticketId),
		issuesSearched,
		page.pulls,
		page.pull(pullId),
		compare,
		branchesTab,
		commitsTab,
		tagsTab,
		blob
	]
		.reduce(
			(chain, at) => chain.step(`${at.describe} answers 404`, missing(at)).sees(notFound),
			flow
		)
		.step("the permalink stays put and names nothing in the repo", namesNothing)
		.sees(not(link("secret.txt")))
		.step("the raw link answers 404", missing(raw))
		.step("the pull's patch answers 404", missing(patch))
		.step(
			"bobbin's own raw url says the repo isn't there",
			typesBobbinRaw(/repository not found/i)
		);

flow("a private repo is read with the viewer cookies by its owner and nobody else")
	.step("leave room for three readers and a merge", async () => {
		test.setTimeout(test.info().timeout + 60_000);
	})
	.actor("owner", { login: "ui" })
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo with a file, a tag and an issue",
		ownsPrivateRepo({ files: { "secret.txt": contents }, tag, issue: issueTitle })
	)
	.step(
		"the owner pushes a branch and opens a pull from it",
		opensPrivatePull({
			branch: pullBranch,
			files: { [pullFile]: pullChange },
			title: pullTitle
		})
	)
	.step("bobbin answers a read that names nobody like a missing repo", async (ctx) => {
		const missing = await bobbin.repoByName(ctx.actor.did, `e2e-missing-${stamp()}`);
		const hidden = await bobbin.repoByName(ctx.actor.did, ctx.repo.name);
		expect([hidden.status, hidden.body?.error]).toEqual([missing.status, missing.body?.error]);
	})

	.open(page.profile)
	.step("signing in set both viewer cookies", holdsViewerCookies)
	.use(readsItAll)
	// tracing the knot and bobbin hops reads them as nobody, and a private repo refuses that
	.use(mergesThrough(through()))
	.step(
		"the pull still reads merged after a reload",
		reloadsUntil(testid("ticketStatePill", { state: "completed" }))
	)
	.open(merged)
	.step("main has the pull's file", reloadsUntil(text(pullChange.trim())))

	.actor("bob")
	.open(page.profile)
	.step("bob has viewer cookies of his own", holdsViewerCookies)
	.use(findsNothing)

	.actor(seeded.charlie)
	.open(page.profile)
	.step("signs out", forgetTheLogin)
	.use(findsNothing)

	.actor("owner")
	.open(page.repo)
	.click(actorMenu)
	.click(testid("signOut"))
	.step("signing out dropped both viewer cookies", dropsViewerCookies)
	.step("her repo page answers 404 again", answers(404, page.repo))
	.sees(notFound)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const bob = (ctx: Ctx) => recall(ctx, "bob");
const collaboratorsComment = within(testid("commentBody"), text(collaboratorsNote));

flow("a private repo's collaborator reads it like its owner until the owner removes them")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo with a file, a tag and an issue",
		ownsPrivateRepo({ files: { "secret.txt": contents }, tag, issue: issueTitle })
	)
	.step(
		"the owner pushes a branch and opens a pull from it",
		opensPrivatePull({
			branch: pullBranch,
			files: { [pullFile]: pullChange },
			title: pullTitle
		})
	)
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))

	.actor("bob")
	.open(page.profile)
	.step("bob has viewer cookies of his own", holdsViewerCookies)
	.use(readsItAll)
	.open(page.issue(ticketId))
	.fill(discussion, collaboratorsNote)
	.click(testid("submit"))
	.trace(commentId, through())
	.reload()
	.step("bob's comment is on the issue after a reload", reloadsUntil(collaboratorsComment))

	.actor(seeded.charlie)
	.open(page.profile)
	.use(findsNothing)
	.step("signs out", forgetTheLogin)
	.use(findsNothing)

	.actor("owner")
	.use(removesCollaborator("bob"))
	.step("bobbin hides the repo from bob again", bobbinLetsIn(bob, false))
	.actor("bob")
	.open(page.profile)
	.use(findsNothing)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const nowhere = "did:plc:e2enotarepoanywhereaaaaa";
const GET_PIPELINE = "org.tangled.ci.getPipeline";

const seesItsPipelines = (flow: Flow) =>
	flow
		.step("the pipelines page renders privately", rendersPrivately(pipelinesPage))
		.sees(pushedPipeline)
		.step("the workflow page renders privately", rendersPrivately(finishedWorkflow))
		.sees(loggedCommand);

const answeredAlike = (hidden: Reply, missing: Reply) =>
	expect([hidden.status, hidden.body?.error]).toEqual([missing.status, missing.body?.error]);

flow("a private repo's pipelines show to its owner and collaborators and nobody else")
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo with a workflow on the spindle",
		ownsPrivateRepo({
			files: { "secret.txt": contents, [workflowPath]: workflow },
			tag,
			issue: issueTitle,
			spindle: config.spindleDid
		})
	)
	.step(
		"spindle runs the workflow to success",
		succeeds((ctx) => spindleReadTokens(ctx.actor, ctx.repo.did))
	)
	.open(page.profile)
	.use(seesItsPipelines)
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))

	.actor("bob")
	.step("spindle reads bob the pipeline with a token the knot minted him", async (ctx) => {
		const read = spindleReadTokens(ctx.actor, ctx.repo.did);
		const reply = await spindle.pipeline(ctx.repo.did, finishedRunOf(ctx).pipeline, read);
		expect(reply.status, JSON.stringify(reply.body)).toBe(200);
	})
	.open(page.profile)
	.step("bob has viewer cookies of his own", holdsViewerCookies)
	.use(seesItsPipelines)

	.actor(seeded.charlie)
	.step("the knot mints charlie no read token, as for a missing repo", async (ctx) => {
		const mint = (repo: string) => mintReadToken(ctx.actor, repo, GET_PIPELINE);
		answeredAlike(await mint(ctx.repo.did), await mint(nowhere));
	})
	.step("spindle answers a read without one like a missing repo", async (ctx) => {
		const { pipeline } = finishedRunOf(ctx);
		for (const read of [spindle.pipeline, spindle.logs])
			answeredAlike(await read(ctx.repo.did, pipeline), await read(nowhere, pipeline));
	})
	.open(page.profile)
	.step("the pipelines page answers 404", missing(pipelinesPage))
	.sees(notFound)
	.step("the workflow page answers 404", missing(finishedWorkflow))
	.sees(notFound)
	.sees(not(loggedCommand))
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const viewerCookiesRunOut = async (ctx: Ctx) => {
	for (const name of [WEB_VIEWER, BOBBIN_VIEWER]) await ctx.page.context().clearCookies({ name });
	await ctx.page.evaluate(() => localStorage.removeItem("tangled.bobbinViewer"));
};

flow("a returning session opens its private repo without a reload")
	.actor("owner")
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo with a file, a tag and an issue",
		ownsPrivateRepo({ files: { "secret.txt": contents }, tag, issue: issueTitle })
	)
	.step("the viewer cookies run out", viewerCookiesRunOut)
	.open(page.repo)
	.step("the repo shows once the viewer cookies are set", async (ctx) => {
		await expect(link("secret.txt").locate(ctx.page, ctx)).toBeVisible({ timeout: 15_000 });
	})
	.step("both viewer cookies were set", holdsViewerCookies);
