import type { Did, Handle } from "@atcute/lexicons/syntax";
import { expect, test, type Response } from "@playwright/test";
import { readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
	accounts,
	collaborators,
	indexers,
	knotReadAs,
	pdsCall,
	repos,
	serviceDo,
	tickets
} from "../harness/api";
import {
	pocketAttested,
	skipsPdsAttestationsFor,
	watchPocketAttestations
} from "../harness/attestations";
import { config, seeded, type Account } from "../harness/config";
import {
	artifactId,
	bobbin,
	button,
	branchesTab,
	commentId,
	component,
	type Ctx,
	declarationId,
	discussion,
	exactLink,
	type Flow,
	flow,
	hydrant,
	knot,
	link,
	manifestId,
	mergeButton,
	not,
	page,
	patchId,
	pds,
	pullId,
	record,
	rkeyOf,
	subscriptionId,
	target,
	type Slot,
	testid,
	text,
	through,
	ticketId,
	where,
	type Where,
	within
} from "../harness/flow";
import { push } from "../harness/git";
import {
	authorizeInline,
	fetchDetails,
	fetched,
	gitUrlField,
	gitUrlMethod,
	grantTheMigrator,
	importName,
	migrate,
	startMigration,
	stubRepo
} from "../harness/migrate";
import { ok, partsOf, request, stamp, until, xrpc, type Reply } from "../harness/net";
import {
	blobUrl,
	bobbinAs,
	bobbinLetsIn,
	declaresRepo,
	makesPrivateInTheForm,
	mintBlobLink,
	mintReadToken,
	opensPrivatePull,
	ownsPrivateImport,
	ownsPrivateRepo,
	privateTreeHas,
	spindleReadTokens,
	viewerToken,
	watchExternalRequests
} from "../harness/private";
import {
	BOBBIN_INDEX_BUDGET,
	aboutOf,
	deliberiHolds,
	noticeBookOf,
	noticesOf,
	privateKnotsOf,
	spindle,
	type Notice
} from "../harness/services";
import {
	addsCollaborator,
	answerWith,
	choosesArtifact,
	finishedRunOf,
	finishedWorkflow,
	forgetTheLogin,
	loggedCommand,
	mergesThrough,
	pipelinesPage,
	pushedPipeline,
	reachesEmptyOverview,
	recall,
	reloadsUntil,
	remember,
	removesCollaborator,
	succeeds,
	workflow,
	workflowPath
} from "../harness/shared";
import { emailVerificationToken } from "../harness/processes";
import { currentDidCookie } from "../harness/signin";

const mergeCommitRoute = "**/xrpc/sh.tangled.git.mergeCommit";

const contents = "only the owner reads this\n";
const tag = "v1.0";
const issueTitle = "an issue only the owner can see";
const strangersIssue = "a stranger's issue once the repo is public";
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

const signsOutFromTheMenu = (flow: Flow) =>
	flow
		.click(actorMenu)
		.click(testid("signOut"))
		.step("signing out dropped both viewer cookies", dropsViewerCookies);

const answers = (status: number, at: Where) => async (ctx: Ctx) => {
	const response = await ctx.page.goto(at.path(ctx));
	expect(response?.status(), `${at.describe} should answer ${status}`).toBe(status);
	return response!;
};

// settles like .open(), so a check after it sees what the page fetched once it hydrated
const rendersPrivately = (at: Where) => async (ctx: Ctx) => {
	const response = await answers(200, at)(ctx);
	expect(response.headers()["cache-control"]).toBe("private, no-store");
	await ctx.settle();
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

const findsNothingAt = (pages: Where[]) => (flow: Flow) =>
	pages
		.reduce(
			(chain, at) => chain.step(`${at.describe} answers 404`, missing(at)).sees(notFound),
			flow
		)
		.step("the permalink stays put and names nothing in the repo", namesNothing)
		.sees(not(link("secret.txt")));

const findsNothing = (flow: Flow) =>
	findsNothingAt([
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
	])(flow)
		.step("the raw link answers 404", missing(raw))
		.step("the pull's patch answers 404", missing(patch))
		.step(
			"bobbin's own raw url says the repo isn't there",
			typesBobbinRaw(/repository not found/i)
		);

flow("a fresh private repo settles to an empty overview without a reload")
	.step("leave room for creation and indexing", async () => test.setTimeout(180_000))
	.actor("owner")
	.member()
	.open(page.newRepo)
	.step("make an empty private repo in the form", makesPrivateInTheForm)
	.at(page.repo, 80_000)
	.step("the empty overview settles without an error", reachesEmptyOverview);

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
	.step(
		"bobbin refuses to merge while the roster is updating",
		answerWith(mergeCommitRoute, 503, "SpaceUpdating", "this repository is updating, try again")
	)
	.click(mergeButton)
	.sees(testid("errorAlert"), "Access to this repository is changing. Try again in a moment.")
	.step("bobbin can merge again", (ctx) => ctx.page.unroute(mergeCommitRoute))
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
	.use(signsOutFromTheMenu)
	.step("her repo page answers 404 again", answers(404, page.repo))
	.sees(notFound)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const privateImportToggle = target("the private switch", (tab) =>
	tab.getByRole("switch", { name: "Private", exact: true })
);
const privateImportName = new WeakMap<Ctx, string>();
const privateImportPdsReads = new WeakMap<Ctx, string[]>();
const importTarget = (ctx: Ctx) => privateImportName.get(ctx)!;

flow(
	"a git url imported as private is visible only to its owner and keeps its declaration off the pds"
)
	.actor("owner")
	.member()
	.open(page.profile)
	.step("watch the pds during migration", async (ctx) => {
		test.setTimeout(240_000);
		const name = `e2e-private-import-${stamp()}`;
		const seen: string[] = [];
		privateImportName.set(ctx, name);
		privateImportPdsReads.set(ctx, seen);
		ctx.page.on("request", (request) => {
			const url = new URL(request.url());
			if (
				url.host === pds.host &&
				(url.href.includes(name) ||
					/\/org\.tangled\.temp\.migrator\.(getTask|listTasks)$/.test(url.pathname))
			)
				seen.push(url.pathname);
		});
	})
	.open(migrate)
	.click(gitUrlMethod)
	.fill(gitUrlField, stubRepo)
	.click(fetchDetails)
	.sees(fetched)
	.fill(importName, importTarget)
	.step("switch the destination to private", async (ctx) => {
		const toggle = privateImportToggle.locate(ctx.page, ctx);
		await expect(toggle).not.toBeChecked();
		await toggle.check();
	})
	.click(startMigration)
	.click(authorizeInline)
	.step("grant the migrator access", grantTheMigrator)
	.step("the visibility choice survived authorization", async (ctx) => {
		await expect(privateImportToggle.locate(ctx.page, ctx)).toBeChecked();
		await expect(fetched.locate(ctx.page, ctx)).toBeVisible();
	})
	.click(startMigration)
	.sees(text("Private repositories stay private on Tangled."))
	.step("the private job finishes and the owner can resolve its repo", async (ctx) => {
		const name = importTarget(ctx);
		const rows = testid("migrationRows").locate(ctx.page, ctx);
		await until("the private migration should finish", 120_000, async () => {
			const said = (await rows.allInnerTexts()).join(" | ");
			if (/Failed/.test(said)) throw new Error(said);
			return [await rows.getByText("Done", { exact: true }).isVisible(), said];
		});
		const found = await until(
			"bobbin should show the owner the imported repo",
			60_000,
			async () => {
				const { status, body } = await bobbinAs(
					ctx.actor,
					"org.tangled.temp.repo.getRepoByName",
					{ owner: ctx.actor.did, name }
				);
				return [status === 200, `getRepoByName answered ${status}`, body];
			}
		);
		ctx.adoptRepo({ name, did: partsOf(found.uri).repo, private: true });
		expect(found.value.visibility).toBe("private");
	})
	.step("the private mirror has the imported files", privateTreeHas("README.md", "src"))
	.open(page.repo)
	.sees(exactLink("README.md"))
	.sees(exactLink("src"))
	.sendsNothingNaming(pds, importTarget)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did)
	.step("neither the browser nor the migrator published private data to the pds", async (ctx) => {
		expect(privateImportPdsReads.get(ctx)).toEqual([]);
		const { status, body } = await request(
			xrpc(config.pdsUrl, "com.atproto.repo.listRecords", {
				repo: ctx.actor.did,
				collection: "org.tangled.repo.declaration"
			})
		);
		expect(status).toBe(200);
		expect(JSON.stringify(body)).not.toContain(ctx.repo.name);
		expect(JSON.stringify(body)).not.toContain(ctx.repo.did);
	})
	.actor(seeded.bob)
	.open(page.profile)
	.step("a stranger gets a missing repo", missing(page.repo))
	.sees(notFound)
	.actor(seeded.charlie)
	.open(page.profile)
	.step("signs out", forgetTheLogin)
	.step("an anonymous viewer gets a missing repo", missing(page.repo))
	.sees(notFound);

const slowRepo = "https://github.tngl.boltless.dev/octostub/slow.git";
const stillImporting = text(/This repository is still being imported/);

flow("the owner of a private import sees it still importing until it lands")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("the owner imports a slow repo as private", ownsPrivateImport(slowRepo))
	.step(
		"bobbin resolves the import for its owner",
		bobbinLetsIn(({ actor }) => actor, true)
	)
	.open(page.repo)
	.sees(stillImporting)
	.step("the import lands", privateTreeHas("hello.txt"))
	.open(page.repo)
	.sees(exactLink("hello.txt"))
	.sees(not(stillImporting));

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

	.actor("owner")
	.use(removesCollaborator("bob"))
	.step("bobbin hides the repo from bob again", bobbinLetsIn(bob, false))
	.actor("bob")
	.open(page.profile)
	.use(findsNothing)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const nowhere = "did:plc:e2enotarepoanywhereaaaaa";
const GET_PIPELINE = "org.tangled.ci.getPipeline";

const opensPrivateWorkflow = async (ctx: Ctx) => {
	const { pipeline } = finishedRunOf(ctx);
	const logs = ctx.page
		.waitForEvent("websocket", (socket) => {
			const url = new URL(socket.url());
			return (
				url.pathname === "/xrpc/org.tangled.ci.subscribePipelineLogs" &&
				url.searchParams.get("repo") === ctx.repo.did &&
				url.searchParams.get("pipeline") === pipeline
			);
		})
		.then((socket) => socket.waitForEvent("framereceived"));
	await Promise.all([logs, rendersPrivately(finishedWorkflow)(ctx)]);
};

const seesItsPipelines = (flow: Flow) =>
	flow
		.step("the pipelines page renders privately", rendersPrivately(pipelinesPage))
		.sees(pushedPipeline)
		.step("the workflow page renders privately and receives its logs", opensPrivateWorkflow)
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
			spindle: new URL(config.spindleUrl).host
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

const unclaimedPages = [
	page.repo,
	page.issues,
	page.issue(ticketId),
	issuesSearched,
	branchesTab,
	commitsTab,
	tagsTab,
	blob
];

// bobbin doubles a 1m backoff per missed claim and rechecks on its 1m tick
const CLAIM_BACKOFF_MS = 60_000;
const CLAIM_TICK_MS = 60_000;

// an ask can come as soon as its backoff runs out, so only one whose backoff ends after the
// declaration is sure to see it, as late as a tick after that
const untilBobbinAsksAgain = (sinceMs: number) => {
	let earliest = 0;
	let latest = 0;
	for (let backoff = CLAIM_BACKOFF_MS; earliest <= sinceMs; backoff *= 2) {
		earliest += backoff;
		latest += backoff + CLAIM_TICK_MS;
	}
	return latest - sinceMs;
};

const repoMadeAt = new WeakMap<Ctx, number>();

const notesTheTime = async (ctx: Ctx) => {
	repoMadeAt.set(ctx, Date.now());
};

const bobbinShowsOwnerOnceItAsksAgain = async (ctx: Ctx) => {
	const wait = untilBobbinAsksAgain(Date.now() - (repoMadeAt.get(ctx) ?? 0)) + CLAIM_TICK_MS;
	test.setTimeout(test.info().timeout + wait);
	await bobbinLetsIn((ctx) => ctx.actor, true, wait)(ctx);
};

const pocketNameIsFree = async (ctx: Ctx) => {
	const { status, body } = await repos.declaration(ctx.actor, ctx.repo.name);
	expect(status, "pocket should not find the declaration").toBeGreaterThanOrEqual(400);
	expect(["RecordNotFound", "NotFound"], "pocket should say the name is free").toContain(
		body?.error
	);
};

flow("a private repo whose owner never declared it is missing to everyone until they do")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.member()
	.open(page.profile)
	.step("note the time", notesTheTime)
	.step(
		"the owner makes a private repo on the knot and never declares it in pocket",
		ownsPrivateRepo({
			files: { "secret.txt": contents },
			tag,
			issue: issueTitle,
			unclaimed: true
		})
	)
	.step("the owner makes bob a collaborator through the knot", async (ctx) => {
		await collaborators.add(ctx.actor, ctx.repo.did, bob(ctx));
	})
	.step("pocket has no declaration for the name", pocketNameIsFree)
	.step("deliberi has synced the issue without a declaration", (ctx) =>
		deliberiHolds(ctx.get(ticketId).uri, true)
	)
	.use(findsNothingAt(unclaimedPages))
	.step(
		"bobbin hides it from the owner",
		bobbinLetsIn((ctx) => ctx.actor, false)
	)
	.step("bobbin hides it from bob", bobbinLetsIn(bob, false))

	.actor("bob")
	.open(page.profile)
	.step("bob has viewer cookies of his own", holdsViewerCookies)
	.use(findsNothingAt(unclaimedPages))

	.actor(seeded.charlie)
	.open(page.profile)
	.use(findsNothingAt(unclaimedPages))
	.step("signs out", forgetTheLogin)
	.use(findsNothingAt(unclaimedPages))

	.actor("owner")
	.step("the owner declares the repo in pocket", declaresRepo)
	.step("bobbin shows the owner the repo", bobbinShowsOwnerOnceItAsksAgain)
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))
	.open(page.repo)
	.step("the repo page renders privately", rendersPrivately(page.repo))
	.sees(link("secret.txt"))

	.actor("bob")
	.open(page.repo)
	.step("the repo page renders privately", rendersPrivately(page.repo))
	.sees(link("secret.txt"))

	.actor(seeded.charlie)
	.open(page.profile)
	.use(findsNothingAt(unclaimedPages))
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const ownersRepos = where(
	"the owner's repositories",
	(ctx) => `/${recall(ctx, "owner").handle}?tab=repos`
);
const repoLink = exactLink((ctx) => ctx.repo.name);
const lock = text("Private repository");
const noRepos = text("No repositories found.");

const indexNowPings = new WeakMap<Ctx, string[]>();
const externalRequests = new WeakMap<Ctx, ReturnType<typeof watchExternalRequests>>();
const appOrigins = new Set(
	[config.webUrl, config.bobbinUrl, config.pdsUrl, config.knotUrl].map(
		(url) => new URL(url).origin
	)
);

const externalRequestsNameNothing = async (ctx: Ctx) => {
	const names = [ctx.repo.did, ctx.repo.name, issueTitle, pullTitle];
	const named = externalRequests.get(ctx)!(names);
	expect(
		named,
		"the owner's browser should not name the repo, issue or pull in external URLs or bodies"
	).toEqual([]);
};

const makesPrivateAndNotesPings = async (ctx: Ctx) => {
	externalRequests.set(ctx, watchExternalRequests(ctx.page, appOrigins));
	const pinged: string[] = [];
	await ctx.page.route("**/_internal/indexnow", async (route) => {
		pinged.push(route.request().postData() ?? route.request().url());
		await route.fulfill({ status: 204 });
	});
	indexNowPings.set(ctx, pinged);
	await makesPrivateInTheForm(ctx);
	skipsPdsAttestationsFor(ctx.repo.did);
};

const pushesPrivateBranches = async (ctx: Ctx) => {
	const { actor, repo } = ctx;
	await push(actor, repo.did, { "secret.txt": contents });
	const { sha } = await push(
		actor,
		repo.did,
		{ [pullFile]: pullChange },
		{ branch: pullBranch, base: "main" }
	);
	await until("bobbin should see the private branch", 60_000, async () => {
		const { status, body } = await bobbinAs(actor, "org.tangled.temp.git.getRef", {
			repo: repo.did,
			ref: `refs/heads/${pullBranch}`
		});
		return [
			status === 200 && body.oid === sha,
			`git.getRef answered ${status} ${JSON.stringify(body)}`
		];
	});
};

const declarationIsInPocket = async (ctx: Ctx) => {
	const reply = await repos.declaration(ctx.actor, ctx.repo.name);
	expect(ok("pocket getRecord", reply).value).toMatchObject({ repo: ctx.repo.did });
};

const knotHost = new URL(config.knotUrl).host;

const pocketNamesTheKnot = (ctx: Ctx) =>
	until(`pocket should list ${knotHost} among the private knots`, 30_000, async () => {
		const knots = await privateKnotsOf(ctx.actor);
		return [knots.includes(knotHost), `it lists ${JSON.stringify(knots)}`];
	});

const viewersOf = (ctx: Ctx): (Account | undefined)[] => [
	recall(ctx, "owner"),
	bob(ctx),
	undefined,
	seeded.charlie
];

const countsOf = (ctx: Ctx) =>
	Promise.all(
		viewersOf(ctx).flatMap((viewer) => [
			bobbinAs(viewer, "org.tangled.repo.countRepos", { subject: recall(ctx, "owner").did }),
			bobbinAs(viewer, "org.tangled.repo.countCollaboratorsBy", { subject: bob(ctx).did })
		])
	).then((replies) => replies.map((reply) => ok("a count", reply).count as number));

const counted = new WeakMap<Ctx, number[]>();

const notesTheCounts = async (ctx: Ctx) => {
	counted.set(ctx, await countsOf(ctx));
};

const countsHaveNotMoved = async (ctx: Ctx) => {
	expect(await countsOf(ctx)).toEqual(counted.get(ctx));
};

const listsTheRepo =
	(viewer: (ctx: Ctx) => Account | undefined, shown: boolean) => async (ctx: Ctx) => {
		const who = viewer(ctx);
		const ofRepo = (uris: string[]) =>
			uris.filter((uri) => uri.startsWith(`at://${ctx.repo.did}/`));
		const listed = async (nsid: string, subject: Account) =>
			ofRepo(
				ok(
					nsid,
					await bobbinAs(who, nsid, { subject: subject.did, limit: "100" })
				).items.map((item: { uri: string }) => item.uri)
			);
		await until(
			`${who?.name ?? "a signed-out visitor"} should ${shown ? "" : "not "}see the repo listed`,
			30_000,
			async () => {
				const found = [
					...(await listed("org.tangled.repo.listRepos", recall(ctx, "owner"))),
					...(await listed("org.tangled.repo.listCollaboratorsBy", bob(ctx)))
				];
				return [found.length === (shown ? 2 : 0), `it lists ${JSON.stringify(found)}`];
			}
		);
	};

const repoSettings = where("the repository settings", (ctx) => `${ctx.repo.path}/settings`);
const finishPublishing = button("Finish publishing");
const publicDeclarationWrite = `${new URL(config.pdsUrl).origin}/xrpc/com.atproto.repo.createRecord`;
const strangersTicketId = record("org.tangled.track.ticket");

for (const recovery of ["repo name", "owner profile"] as const) {
	const interrupted = flow(`an owner can finish publishing a private repo from the ${recovery}`)
		.step("leave room for the public mirror and social index", async () => {
			test.setTimeout(test.info().timeout + 120_000);
		})
		.actor("owner")
		.step("remember the owner", remember("owner"))
		.open(page.profile)
		.step(
			"the owner has a private repo with a file, a tag and an issue",
			ownsPrivateRepo({ files: { "secret.txt": contents }, tag, issue: issueTitle })
		)
		.actor(seeded.charlie)
		.open(page.profile)
		.step("a stranger gets a missing repo", missing(page.repo))
		.actor("owner")
		.open(repoSettings)
		.step(
			"the PDS refuses the public declaration",
			answerWith(publicDeclarationWrite, 502, "UpstreamFailure", "the PDS is down")
		)
		.step("the owner confirms publication", async (ctx) => {
			await ctx.page.getByRole("button", { name: "Make public" }).click();
			const dialog = ctx.page.getByRole("dialog", { name: "Make this repository public?" });
			await expect(dialog).toContainText(/full history/);
			await expect(dialog).toContainText(/deleted issues and comments/);
			await expect(dialog).toContainText(/earlier versions/);
			await dialog.getByRole("button", { name: "Make public" }).click();
		})
		.accepted(manifestId)
		.step("the owner sees that the knot published but the name is not listed", async (ctx) => {
			await expect(ctx.page.getByText(/already public/i)).toBeVisible();
		})
		.actor(seeded.charlie)
		.step("the public name is still missing before the PDS declaration", missing(page.repo))
		.actor("owner");

	if (recovery === "repo name") {
		interrupted
			.step("bobbin shows the owner the published manifest", (ctx) =>
				until("the owner's repo page should see public visibility", 60_000, async () => {
					const { status, body } = await bobbinAs(
						ctx.actor,
						"org.tangled.temp.repo.getRepoByName",
						{ owner: ctx.actor.did, name: ctx.repo.name }
					);
					return [
						status === 200 && body?.value?.visibility === "public",
						`getRepoByName answered ${status} ${JSON.stringify(body)}`
					];
				})
			)
			.device("reopened");
	} else interrupted.window("reopened");

	interrupted.open(recovery === "repo name" ? page.repo : ownersRepos);
	if (recovery === "repo name") {
		interrupted.step("the new device writes the public declaration", async (ctx) => {
			const [response] = await Promise.all([
				ctx.page.waitForResponse(
					(response) =>
						response.url() === publicDeclarationWrite &&
						response.request().postDataJSON()?.collection === declarationId.nsid
				),
				finishPublishing.locate(ctx.page, ctx).click()
			]);
			expect(response.ok(), `createRecord answered ${response.status()}`).toBe(true);
			ctx.adopt(declarationId, await response.json());
		});
	} else {
		interrupted.click(finishPublishing).trace(declarationId, through(pds));
	}
	interrupted
		.step("pocket no longer holds the private declaration", (ctx) =>
			expect(() => pocketNameIsFree(ctx)).toPass({ timeout: 75_000 })
		)
		.sees(not(finishPublishing))
		.window()
		.actor(seeded.charlie)
		.open(page.repo)
		.step("the stranger reads the old file by name", reloadsUntil(link("secret.txt")))
		.open(page.issues)
		.step("the stranger reads the old issue", reloadsUntil(link(issueTitle)))
		.open(ownersRepos)
		.step("the stranger sees the repo on the owner's profile", reloadsUntil(repoLink))
		.sees(not(lock))
		.open(page.newIssue)
		.fill(testid("title"), strangersIssue)
		.click(testid("submit"))
		.trace(strangersTicketId, through(knot, hydrant, bobbin))
		.trace(subscriptionId, through(pds))
		.at(page.issues)
		.sees(link(strangersIssue));
}

const orgPds = "https://tranquil.tngl.boltless.dev";
const orgSlug = `org${stamp()}`.slice(0, 20);
const orgHandle = `${orgSlug}.${new URL(orgPds).hostname}`;
const orgRepoName = `e2e-${stamp()}`;
const orgRepo = where("the organization repository", () => `/${orgHandle}/${orgRepoName}`);
const orgDeclarationWrite = `${orgPds}/xrpc/com.atproto.repo.createRecord`;
const orgSettings = where(
	"the organization's repo settings",
	(ctx) => `${orgRepo.path(ctx)}/settings`
);
const orgRepos = where("the organization's repositories", () => `/${orgHandle}?tab=repos`);
const resolveOrgDid = async (): Promise<Did> => {
	const { body } = await request(
		xrpc(orgPds, "com.atproto.identity.resolveHandle", { handle: orgHandle })
	);
	expect(body?.did).toMatch(/^did:/);
	return body.did;
};

flow("an organization owner can finish publishing its private repository")
	.step("leave room for the public mirror and social index", async () => {
		test.setTimeout(test.info().timeout + 120_000);
	})
	.actor("owner")
	.step("the controller has a verified email", async ({ actor }) => {
		const email = `org-${actor.name}@pds.tngl.boltless.dev`;
		const deliberiDid = `did:web:${new URL(config.deliberiUrl).host}`;
		ok(
			"register the controller's email",
			await serviceDo(
				actor,
				config.deliberiUrl,
				deliberiDid,
				"org.tangled.temp.account.addEmail",
				{ json: { email } }
			)
		);
		ok(
			"verify the controller's email",
			await request(xrpc(config.deliberiUrl, "org.tangled.temp.account.verifyEmail"), {
				method: "POST",
				json: { token: emailVerificationToken(email) }
			})
		);
	})
	.open(page.profile)
	.device("publisher")
	.open(where("the new organization form", () => "/organizations/new"))
	.fill(testid("organizationHandle"), () => orgSlug)
	.click(testid("submit"))
	.at(
		where("the organization welcome", () => `/organizations/${orgHandle}/welcome`),
		30_000
	)
	.step("the organization can create repositories on the knot", async (ctx) => {
		const account = { name: orgSlug, did: await resolveOrgDid(), handle: orgHandle };
		await accounts.makeMember(account);
		ctx.owe("organization knot membership", { kind: "member", account });
	})
	.open(
		where("the organization's invite form", () => `/${orgHandle}?tab=settings&section=invite`)
	)
	.step("invite a member without owner scope", async ({ page }) => {
		const handles = page.getByRole("textbox", { name: "Handles" });
		await handles.fill(seeded.bob.handle);
		await handles.press("Enter");
		await page.getByRole("button", { name: "Invite 1 member" }).click();
	})
	.at(where("the organization's members", () => `/${orgHandle}?tab=settings&section=members`))
	.open(where("the organization's new repo form", () => `/repo/new?owner=${orgHandle}`))
	.sees(button(`Repository owner ${orgHandle}`))
	.fill(testid("name"), () => orgRepoName)
	.step("choose private visibility", (ctx) =>
		ctx.page.getByRole("radio", { name: "Private" }).check()
	)
	.click(testid("submit"))
	.at(orgRepo, 60_000)
	.actor(seeded.bob)
	.open(orgSettings)
	.step("the member reaches general settings", async ({ page }) => {
		await expect(page.getByRole("heading", { name: "General", exact: true })).toBeVisible();
	})
	.sees(not(button("Make public")))
	.sendsNothing(manifestId)
	.actor(seeded.charlie)
	.open(page.profile)
	.step("a stranger cannot see the private repo", missing(orgRepo))
	.actor("owner")
	.device("publisher")
	.open(orgSettings)
	.step(
		"the organization's PDS is down",
		answerWith(orgDeclarationWrite, 502, "UpstreamFailure", "the PDS is down")
	)
	.click(button("Make public"))
	.step("the organization owner confirms publication", async ({ page }) => {
		const dialog = page.getByRole("dialog", { name: "Make this repository public?" });
		await dialog.getByRole("button", { name: "Make public" }).click();
		await expect(dialog.getByText(/already public/i)).toBeVisible();
		await page.unroute(orgDeclarationWrite);
	})
	.actor(seeded.charlie)
	.step("a stranger still cannot see the public name", missing(orgRepo))
	.actor(seeded.bob)
	.step("the member sees the public manifest", async (ctx) => {
		const owner = await resolveOrgDid();
		await until("the member can see the public manifest", 60_000, async () => {
			const { status, body } = await bobbinAs(
				ctx.actor,
				"org.tangled.temp.repo.getRepoByName",
				{
					owner,
					name: orgRepoName
				}
			);
			return [
				status === 200 && body?.value?.visibility === "public",
				`getRepoByName answered ${status} ${JSON.stringify(body)}`
			];
		});
	})
	.step("the member can open the repository", answers(200, orgRepo))
	.sees(not(finishPublishing))
	.sendsNothing(declarationId)
	.actor("owner")
	.device("publisher")
	.open(orgRepos)
	.step("recovery creates the declaration in the organization's PDS", async (ctx) => {
		const [response] = await Promise.all([
			ctx.page.waitForResponse(
				(response) =>
					response.url() === orgDeclarationWrite &&
					response.request().postDataJSON()?.collection === declarationId.nsid
			),
			finishPublishing.locate(ctx.page, ctx).click()
		]);
		expect(response.ok(), `createRecord answered ${response.status()}`).toBe(true);
		expect(response.request().postDataJSON()?.repo).toBe(await resolveOrgDid());
	})
	.sees(not(finishPublishing))
	.actor(seeded.charlie)
	.step("a stranger can open the public repository", answers(200, orgRepo));

flow("a private repo made in the form is listed with a lock to its members and to nobody else")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 150_000);
	})
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.step("remember the owner", remember("owner"))
	.member()
	.step("note what the counts say", notesTheCounts)
	.open(page.newRepo)
	.step("watch the owner's pocket writes", watchPocketAttestations)
	.step("the owner makes a private repo in the form", makesPrivateAndNotesPings)
	.at(page.repo, 45_000)
	.step("the owner's pocket holds the declaration", declarationIsInPocket)
	.step("pocket remembers which knot holds a private repo", pocketNamesTheKnot)
	.step(
		"bobbin shows the owner the repo",
		bobbinLetsIn((ctx) => ctx.actor, true)
	)
	.open(page.newIssue)
	.fill(within(component("IssueForm"), testid("title")), issueTitle)
	.click(within(component("IssueForm"), testid("submit")))
	.trace(ticketId, through())
	.at(page.issues, BOBBIN_INDEX_BUDGET)
	.sees(link(issueTitle))
	.step("pocket kept the issue attestation", pocketAttested(ticketId))
	.step("the owner pushes two private branches", pushesPrivateBranches)
	.open(page.newPull({ from: pullBranch, into: "main" }))
	.fill(within(component("PullCompose"), testid("title")), pullTitle)
	.click(within(component("PullCompose"), testid("submit")))
	.trace(pullId, through())
	.trace(patchId, through())
	.at(page.pulls)
	.sees(link(pullTitle))
	.step("pocket kept the pull attestation", pocketAttested(pullId))
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))
	.open(ownersRepos)
	.sees(repoLink)
	.sees(lock)
	.step(
		"bobbin lists it to the owner",
		listsTheRepo((ctx) => ctx.actor, true)
	)

	.actor("bob")
	.open(page.profile)
	.step("bob has viewer cookies of his own", holdsViewerCookies)
	.open(ownersRepos)
	.sees(repoLink)
	.sees(lock)
	.step(
		"bobbin lists it to bob",
		listsTheRepo((ctx) => ctx.actor, true)
	)

	.actor(seeded.charlie)
	.open(ownersRepos)
	.sees(noRepos)
	.sees(not(lock))
	.step(
		"bobbin lists it to a stranger",
		listsTheRepo((ctx) => ctx.actor, false)
	)
	.step("signs out", forgetTheLogin)
	.open(ownersRepos)
	.sees(noRepos)
	.sees(not(lock))
	.step(
		"bobbin lists it to nobody",
		listsTheRepo(() => undefined, false)
	)

	.step("no count moved", countsHaveNotMoved)
	.step("the repo, issue and pull forms sent no IndexNow ping", async (ctx) => {
		expect(indexNowPings.get(ctx)).toEqual([]);
	})
	.step(
		"the owner's browser named none of them in external URLs or bodies",
		externalRequestsNameNothing
	)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const MANIFEST = "org.tangled.repo.manifest";

const knotAnswersMissing = (ctx: Ctx) =>
	until(
		"the knot should answer for the rolled back repo like a made-up one",
		30_000,
		async () => {
			const ask = (repo: string) =>
				knotReadAs(ctx.actor, repo, "com.atproto.repo.getRecord", {
					repo,
					collection: MANIFEST,
					rkey: "self"
				});
			const [rolledBack, madeUp] = [await ask(ctx.repo.did), await ask(nowhere)];
			return [
				madeUp.body?.error === "RepoNotFound" &&
					rolledBack.status === madeUp.status &&
					rolledBack.body?.error === madeUp.body?.error,
				`the knot answers ${rolledBack.status} ${JSON.stringify(rolledBack.body)}`
			];
		}
	);

flow("a private repo made while pocket is down is rolled back off the knot")
	.actor("owner")
	.member()
	.open(page.newRepo)
	.step(
		"pocket answers every declaration with an error",
		answerWith(/com\.bad-example\.pocket\.putRecord/, 502, "UpstreamFailure", "pocket is down")
	)
	.step("the owner makes a private repo in the form", makesPrivateInTheForm)
	.sees(testid("errorAlert"))
	.at(page.newRepo)
	.step("the knot no longer has the repo", knotAnswersMissing)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const makesPrivateAndLosesPocketAck = async (ctx: Ctx) => {
	const actor = ctx.actor;
	let stored: Reply | undefined;
	const endpoint = new URL("/xrpc/com.bad-example.pocket.putRecord", config.bobbinUrl).href;
	await ctx.page.route(endpoint, async (route) => {
		const put = route.request().postDataJSON();
		if (put?.collection !== "org.tangled.repo.declaration") return route.fallback();
		const upstream = await route.fetch();
		if (!upstream.ok()) return route.fulfill({ response: upstream });
		try {
			stored = await repos.declaration(actor, put.rkey);
		} finally {
			await route.abort("failed");
		}
	});
	await makesPrivateInTheForm(ctx);
	await expect
		.poll(() => stored, {
			message: "a real pocket write should land before its response is lost",
			timeout: 30_000
		})
		.toBeDefined();
	expect(ok("pocket getRecord before the lost response", stored!).value.repo).toBe(ctx.repo.did);
};

flow("a private repo is rolled back even when pocket stores its declaration and loses the reply")
	.actor("owner")
	.member()
	.open(page.newRepo)
	.step(
		"the browser's pocket declaration lands but its response is lost",
		makesPrivateAndLosesPocketAck
	)
	.sees(testid("errorAlert"))
	.at(page.newRepo)
	.step("the knot no longer has the repo", knotAnswersMissing)
	.step("pocket no longer reserves the name", pocketNameIsFree)
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);

const theOwner = (ctx: Ctx) => recall(ctx, "owner");
const theStranger = (ctx: Ctx) => recall(ctx, "fan");

const aClaimedRepoWithBob = (flow: Flow) =>
	flow
		.actor("bob")
		.step("remember bob", remember("bob"))
		.actor("owner")
		.step("remember the owner", remember("owner"))
		.member()
		.open(page.profile)
		.step(
			"the owner has a private repo with a file, a tag and an issue",
			ownsPrivateRepo({ files: { "secret.txt": contents }, tag, issue: issueTitle })
		)
		.use(addsCollaborator("bob"))
		.step("bobbin shows bob the repo", bobbinLetsIn(bob, true));

const bobsIssue = record("org.tangled.track.ticket");
const ownersIssue = record("org.tangled.track.ticket");
const laterIssue = record("org.tangled.track.ticket");

const opens =
	(slot: Slot, by: (ctx: Ctx) => Account, title: string, naming?: (ctx: Ctx) => Account) =>
	async (ctx: Ctx) => {
		// a mention needs the did too or deliberi drops it
		const body = naming && {
			body: {
				$type: "org.tangled.markup.markdown" as const,
				text: `over to you @${naming(ctx).handle}`,
				mentions: [
					{
						$type: "org.tangled.markup.markdown#mentionUser" as const,
						handle: naming(ctx).handle as Handle,
						did: naming(ctx).did as Did
					}
				]
			}
		};
		ctx.set(slot, await tickets.open(by(ctx), ctx.repo.did, title, body));
	};

const holds =
	(slot: Slot, holding = true) =>
	async (ctx: Ctx) =>
		deliberiHolds(ctx.get(slot).uri, holding);

const aboutTicket = (uri: string) => (notice: Notice) =>
	notice.uri === uri || aboutOf(notice) === uri;

const toldOf = (who: (ctx: Ctx) => Account, slot: Slot, type: string) => async (ctx: Ctx) => {
	const uri = ctx.get(slot).uri;
	await until(
		`deliberi should tell ${who(ctx).name} of a ${type} on ${uri}`,
		30_000,
		async () => {
			const found = (await noticesOf(who(ctx))).filter(aboutTicket(uri));
			return [
				found.some((notice) => notice.type === type),
				`it lists ${JSON.stringify(found.map((notice) => notice.type))}`
			];
		}
	);
};

const noticesAbout = async (ctx: Ctx, who: Account) =>
	(await noticesOf(who)).filter((notice) => notice.repoDid === ctx.repo.did);

const noticeIsAbout = (who: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
	expect(await noticesAbout(ctx, who(ctx)), `${who(ctx).name}'s notifications`).not.toEqual([]);
};

const books = new WeakMap<Ctx, Record<string, Awaited<ReturnType<typeof noticeBookOf>>>>();

const notesBook = (label: string, who: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
	books.set(ctx, { ...books.get(ctx), [label]: await noticeBookOf(who(ctx)) });
};

const bookStays = (label: string, who: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
	const kept = books.get(ctx)?.[label];
	if (!kept) throw new Error(`nobody noted ${label}'s notifications`);
	expect(await noticeBookOf(who(ctx)), `${who(ctx).name}'s notifications`).toEqual(kept);
};

flow("deliberi tells a private repo's members about it and nobody else")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.actor("fan")
	.step("remember the stranger", remember("fan"))
	.use(aClaimedRepoWithBob)
	.step("the stranger subscribes to the repo's did on their own pds", async (ctx) => {
		const stranger = theStranger(ctx);
		const made = await pdsCall(stranger, "com.atproto.repo.createRecord", {
			collection: "org.tangled.feed.subscription",
			record: {
				$type: "org.tangled.feed.subscription",
				subject: { $type: "org.tangled.feed.subscription#repo", did: ctx.repo.did },
				createdAt: new Date().toISOString()
			}
		});
		await deliberiHolds(made.uri, true);
	})
	.step("note the stranger's notifications", notesBook("fan", theStranger))
	.step(
		"bob opens an issue that mentions the stranger",
		opens(bobsIssue, bob, "an issue the stranger is named in", theStranger)
	)
	.step("deliberi has the issue", holds(bobsIssue))
	.step("deliberi told the owner", toldOf(theOwner, bobsIssue, "issue_created"))
	.step("the stranger's notifications are what they were", bookStays("fan", theStranger));

flow("deliberi tells nobody about a private repo that no declaration claims")
	.actor("bob")
	.step("remember bob", remember("bob"))
	.actor("owner")
	.step("remember the owner", remember("owner"))
	.member()
	.open(page.profile)
	.step(
		"the owner makes a private repo on the knot and never declares it in pocket",
		ownsPrivateRepo({
			files: { "secret.txt": contents },
			tag,
			issue: issueTitle,
			unclaimed: true
		})
	)
	.step("the owner makes bob a collaborator through the knot", async (ctx) => {
		await collaborators.add(ctx.actor, ctx.repo.did, bob(ctx));
	})
	.step("bob opens an issue", opens(bobsIssue, bob, "an issue in a repo nobody claimed"))
	.step("deliberi has the issue", holds(bobsIssue))
	.step("neither the owner nor bob has a notification about the repo", async (ctx) => {
		expect(await noticesAbout(ctx, theOwner(ctx))).toEqual([]);
		expect(await noticesAbout(ctx, bob(ctx))).toEqual([]);
	});

const mirrorBlocked = (blocked: string[]) => async (ctx: Ctx) => {
	await indexers.block(ctx.actor, ctx.repo.did, blocked);
};

const lapses = (flow: Flow) =>
	flow
		.step("the owner blocks the mirror on the repo", mirrorBlocked([config.mirrorDid]))
		.step("bobbin hides the repo from the owner", bobbinLetsIn(theOwner, false));

const comesBackWithApiRenewal = (flow: Flow) =>
	flow
		.step("the owner unblocks the mirror", mirrorBlocked([]))
		.step("the owner renews the lease", async (ctx) => {
			await indexers.refreshLease(ctx.actor, ctx.repo.did);
		})
		.step("bobbin shows the owner the repo again", bobbinLetsIn(theOwner, true));

flow("deliberi keeps a private repo's notifications through a lapse and syncs it again")
	.step("leave room for a lapse", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.use(aClaimedRepoWithBob)
	.step("bob opens an issue", opens(bobsIssue, bob, "an issue from before the lapse"))
	.step("deliberi has the issue", holds(bobsIssue))
	.step("deliberi told the owner", toldOf(theOwner, bobsIssue, "issue_created"))
	.step("note the owner's notifications", notesBook("owner", theOwner))
	.use(lapses)
	.step("deliberi drops its copy of the repo", holds(bobsIssue, false))
	.step("the owner's notifications are what they were", bookStays("owner", theOwner))
	.step("the owner unblocks the mirror through the knot", mirrorBlocked([]))
	.actor("bob", { login: "ui" })
	.open(page.profile)
	.step("bob's keeper refreshed the repo on its first pass", async (ctx) => {
		await expect
			.poll(
				() =>
					ctx.page.evaluate(
						({ actor, repo }) => {
							const held = JSON.parse(
								localStorage.getItem(`tangled.leases.${actor}`) ?? "null"
							);
							return held?.repos?.[repo]?.at ?? 0;
						},
						{ actor: ctx.actor.did, repo: ctx.repo.did }
					),
				{ timeout: 30_000 }
			)
			.toBeGreaterThan(0);
	})
	.actor("owner")
	.step("bobbin shows the owner the repo again", bobbinLetsIn(theOwner, true))
	.step("deliberi syncs the repo again", holds(bobsIssue))
	.step("the owner's notifications are what they were", bookStays("owner", theOwner))
	.step("bob opens another issue", opens(laterIssue, bob, "an issue from after the lapse"))
	.step("deliberi has the issue", holds(laterIssue))
	.step("deliberi told the owner", toldOf(theOwner, laterIssue, "issue_created"))
	.step("the owner has one notification for each issue and no more", async (ctx) => {
		const found = (await noticesAbout(ctx, theOwner(ctx))).map((notice) => notice.uri).sort();
		expect(found).toEqual([ctx.get(bobsIssue).uri, ctx.get(laterIssue).uri].sort());
	});

flow("deliberi drops a collaborator's notifications when they were removed during a lapse")
	.step("leave room for a lapse", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.use(aClaimedRepoWithBob)
	.step("bob opens an issue", opens(bobsIssue, bob, "an issue from bob"))
	.step("deliberi has the issue", holds(bobsIssue))
	.step(
		"the owner opens an issue that mentions bob",
		opens(ownersIssue, theOwner, "an issue that names bob", bob)
	)
	.step("deliberi has the issue", holds(ownersIssue))
	.step("deliberi told bob he was mentioned", toldOf(bob, ownersIssue, "user_mentioned"))
	.step("the notice is filed under the repo", noticeIsAbout(bob))
	.step("deliberi told the owner", toldOf(theOwner, bobsIssue, "issue_created"))
	.step("note the owner's notifications", notesBook("owner", theOwner))
	.use(lapses)
	.step("deliberi drops its copy of the repo", holds(ownersIssue, false))
	.step("the owner removes bob through the knot", async (ctx) => {
		await collaborators.remove(ctx.actor, ctx.repo.did, bob(ctx));
	})
	.use(comesBackWithApiRenewal)
	.step("deliberi syncs the repo again", holds(ownersIssue))
	.step("bob has no notification about the repo any more", (ctx) =>
		until("deliberi should have dropped bob's notifications", 30_000, async () => {
			const left = await noticesAbout(ctx, bob(ctx));
			return [left.length === 0, `it still lists ${JSON.stringify(left)}`];
		})
	)
	.step("the owner's notifications are what they were", bookStays("owner", theOwner));

flow("deliberi forgets a private repo that was deleted and every notification about it")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 60_000);
	})
	.use(aClaimedRepoWithBob)
	.step("bob opens an issue", opens(bobsIssue, bob, "an issue from bob"))
	.step("deliberi has the issue", holds(bobsIssue))
	.step(
		"the owner opens an issue that mentions bob",
		opens(ownersIssue, theOwner, "an issue that names bob", bob)
	)
	.step("deliberi has the issue", holds(ownersIssue))
	.step("deliberi told the owner", toldOf(theOwner, bobsIssue, "issue_created"))
	.step("deliberi told bob he was mentioned", toldOf(bob, ownersIssue, "user_mentioned"))
	.step("the notices are filed under the repo", async (ctx) => {
		await noticeIsAbout(theOwner)(ctx);
		await noticeIsAbout(bob)(ctx);
	})
	.step("pocket holds the declaration before deletion", declarationIsInPocket)
	.open(page.settings)
	.click(testid("setConfirmDelete"))
	.fill(testid("confirmName"), (ctx) => ctx.repo.name)
	.click(testid("destroy"))
	.at(page.profile, 30_000)
	.step("pocket no longer reserves the name", pocketNameIsFree)
	.step("deliberi no longer holds the repo", holds(ownersIssue, false))
	.step("nobody has a notification about the repo", (ctx) =>
		until("deliberi should have dropped every notification", 30_000, async () => {
			const left = [
				...(await noticesAbout(ctx, theOwner(ctx))),
				...(await noticesAbout(ctx, bob(ctx)))
			];
			return [left.length === 0, `it still lists ${JSON.stringify(left)}`];
		})
	);

const carol = (ctx: Ctx) => recall(ctx, "carol");

// a record written after the deletion only shows deliberi got past it
const deliberiReadsPast = (who: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
	const made = await pdsCall(who(ctx), "com.atproto.repo.createRecord", {
		collection: "org.tangled.feed.subscription",
		record: {
			$type: "org.tangled.feed.subscription",
			subject: { $type: "org.tangled.feed.subscription#repo", did: ctx.repo.did },
			createdAt: new Date().toISOString()
		}
	});
	await deliberiHolds(made.uri, true);
};

flow("a deleted owner's private repo hides from its collaborators and tells them nothing more")
	.step("leave room for four readers", async () => {
		test.setTimeout(test.info().timeout + 90_000);
	})
	.actor("carol")
	.step("remember carol", remember("carol"))
	.use(aClaimedRepoWithBob)
	.step("the owner makes carol a collaborator through the knot", async (ctx) => {
		await collaborators.add(ctx.actor, ctx.repo.did, carol(ctx));
	})
	.step("bobbin shows carol the repo", bobbinLetsIn(carol, true))
	.step(
		"carol opens an issue that mentions bob",
		opens(bobsIssue, carol, "an issue that names bob", bob)
	)
	.step("deliberi told bob he was mentioned", toldOf(bob, bobsIssue, "user_mentioned"))
	.step("the owner's account is deleted", async (ctx) => {
		await accounts.remove(theOwner(ctx));
	})
	.step("bobbin hides the repo from bob", bobbinLetsIn(bob, false))
	.step("bobbin hides the repo from carol", bobbinLetsIn(carol, false))
	.step("deliberi reads past the deletion", deliberiReadsPast(carol))
	.step("note bob's notifications", notesBook("bob", bob))
	.step(
		"carol opens another issue that mentions bob",
		opens(laterIssue, carol, "an issue after the owner left", bob)
	)
	.step("deliberi has the issue", holds(laterIssue))
	.step("bob's notifications are what they were", bookStays("bob", bob));

const bobsViewer = new WeakMap<Ctx, string>();

flow("a deleted collaborator's viewer token stops opening the private repo its owner keeps")
	.use(aClaimedRepoWithBob)
	.step("bob holds a viewer token", async (ctx) => {
		bobsViewer.set(ctx, await viewerToken(bob(ctx)));
	})
	.step("bob's account is deleted", async (ctx) => {
		await accounts.remove(bob(ctx));
	})
	.step(
		"bobbin hides the repo from bob's token",
		bobbinLetsIn(bob, false, 60_000, (ctx) => bobsViewer.get(ctx)!)
	)
	.step("bobbin still shows the owner the repo", bobbinLetsIn(theOwner, true));

const release = { name: "release.txt", contents: "only the repo's members get this\n" };
const tagPage = where("the tag's page", (ctx) => `${ctx.repo.path}/tags/${tag}`);
const artifactBlobs = new WeakMap<Ctx, string>();
const artifactRoute = where(
	"the artifact's download",
	(ctx) => `${ctx.repo.path}/artifacts/${rkeyOf(ctx, artifactId)}`
);
const artifactLink = testid("artifactDownload");
const links = new WeakMap<Ctx, { link: string; expires: number }>();

const readsArtifactFromKnot = async (ctx: Ctx) => {
	const { repo, collection, rkey } = partsOf(ctx.get(artifactId).uri);
	expect(repo).toBe(ctx.repo.did);
	const stored = ok(
		"knot getRecord",
		await knotReadAs(ctx.actor, repo, "com.atproto.repo.getRecord", { repo, collection, rkey })
	);
	expect(stored).toMatchObject({
		cid: ctx.get(artifactId).cid,
		value: { name: release.name, subject: { oid: ctx.repo.heads.main } }
	});
	const blob = stored.value.artifact?.ref?.$link;
	expect(blob, "the release record should refer to the uploaded blob").toEqual(
		expect.any(String)
	);
	artifactBlobs.set(ctx, blob);
};

const missingArtifact = (at: Where) => async (ctx: Ctx) =>
	namesNone(ctx, await answers(404, at)(ctx), [
		...hiddenWords,
		release.name,
		release.contents.trim()
	]);

const downloadsTheArtifact = async (ctx: Ctx) => {
	const [download] = await Promise.all([
		ctx.page.waitForEvent("download"),
		artifactLink.locate(ctx.page, ctx).click()
	]);
	expect(download.suggestedFilename(), "the browser should save the file under its name").toBe(
		release.name
	);
	const saved = join(tmpdir(), `e2e-artifact-${Date.now()}-${release.name}`);
	await download.saveAs(saved);
	try {
		expect(await readFile(saved, "utf8")).toBe(release.contents);
	} finally {
		await rm(saved, { force: true });
	}
};

const hasTheArtifact = (flow: Flow) =>
	flow
		.open(tagPage)
		.sees(artifactLink)
		.step("the browser downloads the file under its name", downloadsTheArtifact);

const blobIsMissing = (link?: string) => async (ctx: Ctx) => {
	const blobCid = artifactBlobs.get(ctx)!;
	const read = (repo: string) => request(blobUrl(repo, blobCid, link));
	const [hidden, missing] = await Promise.all([read(ctx.repo.did), read(nowhere)]);
	expect(missing.body?.error).toBe("RepoNotFound");
	answeredAlike(hidden, missing);
};

const findsNoArtifact = (flow: Flow) =>
	flow
		.step("the tag page answers 404", missingArtifact(tagPage))
		.sees(notFound)
		.step("the artifact's download answers 404", missingArtifact(artifactRoute))
		.step("the knot answers a plain read of the file like a made-up repo", blobIsMissing());

flow(
	"a private repo's artifact downloads for its members until removed and is missing to everyone else"
)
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
	.open(tagPage)
	.step("watch the owner's pocket writes", watchPocketAttestations)
	.step(
		"the owner selects a release file in the tag's upload control",
		choosesArtifact(release.name, release.contents)
	)
	.trace(artifactId, through())
	.step("the knot holds the artifact for the tag commit", readsArtifactFromKnot)
	.step("pocket kept the artifact attestation", pocketAttested(artifactId))
	.step("the owner downloads the file under its name", downloadsTheArtifact)
	.use(addsCollaborator("bob"))
	.step("bobbin shows bob the repo", bobbinLetsIn(bob, true))

	.actor("bob", { login: "ui" })
	.open(page.profile)
	.step("bob's login set both viewer cookies", holdsViewerCookies)
	.use(hasTheArtifact)
	.use(signsOutFromTheMenu)
	.use(findsNoArtifact)

	.actor(seeded.charlie)
	.step("the knot mints charlie no link, as for a missing repo", async (ctx) => {
		const blobCid = artifactBlobs.get(ctx)!;
		const mint = (repo: string) => mintBlobLink(ctx.actor, repo, blobCid, release.name);
		answeredAlike(await mint(ctx.repo.did), await mint(nowhere));
	})
	.open(page.profile)
	.use(findsNoArtifact)

	.actor("owner")
	.step("bob mints a link and it opens the file", async (ctx) => {
		const blobCid = artifactBlobs.get(ctx)!;
		const minted = ok(
			"the knot minting bob a link",
			await mintBlobLink(bob(ctx), ctx.repo.did, blobCid, release.name)
		);
		const link = minted.token as string;
		const expires = Date.parse(minted.expiresAt);
		expect(link, "the mint should return a token").toBeTruthy();
		const reply = await request(blobUrl(ctx.repo.did, blobCid, link));
		expect([reply.status, reply.body]).toEqual([200, release.contents]);
		links.set(ctx, { link, expires });
	})
	.use(removesCollaborator("bob"))
	.step("bob's still-live link answers like a made-up repo's", async (ctx) => {
		const { link, expires } = links.get(ctx)!;
		await blobIsMissing(link)(ctx);
		expect(
			expires - Date.now(),
			"the link must still be live after both probes"
		).toBeGreaterThan(5_000);
	})
	.sendsNothingNaming(pds, (ctx) => ctx.repo.did);
