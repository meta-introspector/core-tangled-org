import { expect, test } from "@playwright/test";

import { importStatus, knotRecord } from "../harness/api";
import { config, seeded } from "../harness/config";
import {
	bobbin,
	button,
	component,
	type Ctx,
	declarationId,
	exactLink,
	flow,
	type Flow,
	git,
	hydrant,
	knot,
	knotCopy,
	manifestId,
	not,
	page,
	pds,
	refsId,
	target,
	testid,
	text,
	through,
	where,
	within
} from "../harness/flow";
import { lsRemote, push } from "../harness/git";
import { partsOf, selfUri, stamp, until } from "../harness/net";
import { base, forgetTheLogin, manifestOf, mirrorLists, recall, remember } from "../harness/shared";

const files = { "README.md": "hello from e2e\n" };

flow("forking a repo")
	.actor("owner")
	.repo()
	.push(files)

	.actor("forker")
	.fork()
	.follow(manifestId, through(knotCopy, hydrant, bobbin))
	.step("the manifest names the upstream", async (ctx) => {
		const value = await knot.has(ctx.get(manifestId));
		expect(value.source).toMatchObject({ did: ctx.upstream.did });
	})
	.step("the fork starts from the upstream's commit", async (ctx) => {
		expect(await lsRemote(ctx.actor, ctx.repo.did)).toMatchObject({
			"refs/heads/main": ctx.pushed.sha
		});
	});

flow("pushing to a fork")
	.actor("owner")
	.repo()
	.push(files)

	.actor("forker")
	.fork()
	.push({ "fork.txt": "only in the fork\n" })
	.follow(refsId, through(git, knotCopy, hydrant, bobbin))
	.step("the fork moved and the upstream didn't", async (ctx) => {
		expect((await lsRemote(ctx.actor, ctx.repo.did))["refs/heads/main"]).toBe(ctx.pushed.sha);
		expect((await lsRemote(ctx.actor, ctx.upstream.did))["refs/heads/main"]).toBe(
			ctx.upstream.heads.main
		);
	});

// one flow at a time per worker, so a module-level let is safe
let made = "";

flow("creating a repo from the new repository form")
	.actor("owner")
	.member()
	.step("pick a name", async () => {
		made = `e2e-${stamp()}`;
	})

	.open(page.newRepo)
	.fill(testid("name"), () => made)
	.fill(testid("description"), "made by the form")
	.click(testid("submit"))
	.traceNewRepo(() => made, through(pds, hydrant, bobbin))
	.follow(manifestId, through(knotCopy, hydrant, bobbin))
	.step("the manifest names the declaration and carries the description", async (ctx) => {
		expect(await manifestOf(ctx)).toMatchObject({
			declaration: { owner: ctx.actor.did, name: made },
			description: "made by the form"
		});
	})
	.at(page.repo)
	.reload()
	.sees(
		target("the repo's name", (tab, ctx) =>
			tab.getByRole("link", { name: ctx.repo.name, exact: true }).first()
		)
	);

// no .mirrored() and no reload, the form itself has to wait for the mirror
flow("creating a repo from the form opens a page that already works")
	.actor("owner")
	.member()
	.step("pick a name", async () => {
		made = `e2e-${stamp()}`;
	})

	.open(page.newRepo)
	.fill(testid("name"), () => made)
	.click(testid("submit"))
	.traceNewRepo(() => made, through(pds, hydrant, bobbin))
	.at(page.repo, 45_000)
	.sees(testid("emptyRepoNote"));

flow("a name the owner already has is refused by the form")
	.actor("owner")
	.repo()

	.open(page.newRepo)
	.fill(testid("name"), (ctx) => ctx.repo.name)
	.click(testid("submit"))
	.sees(testid("errorAlert"))
	.at(page.newRepo);

const typedName = testid("confirmName");

flow("the delete dialog forgets a name you typed and cancelled")
	.actor("owner")
	.repo()

	.open(page.settings)
	.click(testid("setConfirmDelete"))
	.fill(typedName, (ctx) => ctx.repo.name)
	.click(testid("clearConfirmDelete"))
	.click(testid("setConfirmDelete"))
	.step("the name field is empty again", async (ctx) => {
		await expect(typedName.locate(ctx.page, ctx)).toHaveValue("");
	})
	.step("the delete button is disabled again", async (ctx) => {
		await expect(testid("destroy").locate(ctx.page, ctx)).toBeDisabled();
	});

flow("a repo nobody pushed to says it is empty")
	.actor("owner")
	.repo()
	.mirrored()
	.open(page.repo)
	.sees(testid("emptyRepoNote"));

const confirm = testid("destroy");

flow("deleting a repo")
	.actor("owner")
	.repo()

	.open(page.settings)
	.click(testid("setConfirmDelete"))
	.fill(testid("confirmName"), (ctx) => ctx.repo.name)
	.click(confirm)
	.sends(declarationId, pds, (ctx) => ({ rkey: ctx.repo.name }), "delete")
	.trace(declarationId, through(pds, hydrant, bobbin))
	// the page only asks the knot once the declaration is gone everywhere
	.step("the knot has dropped the repo", (ctx) =>
		until(`the knot should have dropped ${ctx.repo.did}`, 10_000, async () => [
			(await knotRecord(selfUri(ctx.repo.did, manifestId.nsid))) === undefined,
			"it still has the manifest"
		])
	)
	.at(page.profile);

const forkForm = where("the fork form", (ctx) => `${ctx.repo.path}/fork`);
const forkLink = testid("fork");
let upstreamOfFork = { did: "", handle: "", name: "" };
const noteUpstream = async (ctx: Ctx) => {
	upstreamOfFork = { did: ctx.repo.did, handle: ctx.actor.handle, name: ctx.repo.name };
};

flow("forking a repo from its Fork button")
	.actor("owner")
	.repo()
	.push(base)
	.step("note the upstream", noteUpstream)
	.step("remember the owner", remember("owner"))

	.actor("forker")
	.member()
	.open(page.repo)
	.click(forkLink)
	.at(forkForm)
	.click(testid("submit"))
	.traceNewRepo((ctx) => ctx.repo.name, through(pds, hydrant, bobbin))
	.follow(manifestId, through(knotCopy, hydrant, bobbin))
	.step("the manifest names the upstream", async (ctx) => {
		expect((await manifestOf(ctx)).source).toMatchObject({ did: upstreamOfFork.did });
	})
	.step("the fork starts from the upstream's commit", async (ctx) => {
		expect(await lsRemote(ctx.actor, ctx.repo.did)).toMatchObject({
			"refs/heads/main": (await lsRemote(recall(ctx, "owner"), upstreamOfFork.did))[
				"refs/heads/main"
			]
		});
	})
	.at(page.repo)
	.reload()
	.sees(testid("forkedFromPrefix"))
	.sees(exactLink(() => `${upstreamOfFork.handle}/${upstreamOfFork.name}`));

// no .mirrored() and no reload, the form itself has to wait for the fork's files to be mirrored
flow("forking a repo from its Fork button opens a page that already has the files")
	.actor("owner")
	.repo()
	.push(base)

	.actor("forker")
	.member()
	.open(page.repo)
	.click(forkLink)
	.at(forkForm)
	.click(testid("submit"))
	.traceNewRepo((ctx) => ctx.repo.name, through(pds, hydrant, bobbin))
	.at(page.repo, 45_000)
	// the commit message is also called e2e, so a link by name finds two
	.sees(target("the e2e directory", (tab) => tab.locator('a[href$="/tree/main/e2e"]')));

const syncFork = button("Sync fork");
let upstreamHead = "";

flow("syncing a fork brings in what the upstream pushed since")
	.actor("owner")
	.repo()
	.push(base)
	.step("note the upstream", noteUpstream)
	.step("remember the owner", remember("owner"))

	.actor("forker")
	.fork()
	.step("the upstream moves on", async (ctx) => {
		({ sha: upstreamHead } = await push(
			recall(ctx, "owner"),
			upstreamOfFork.did,
			{ "later.txt": "pushed after the fork\n" },
			{ branch: "main" }
		));
	})
	.open(page.repo)
	.sees(syncFork)
	.click(syncFork)
	.step("the fork's main is the upstream's new commit", async (ctx) => {
		await until(`the fork should be at ${upstreamHead}`, 20_000, async () => {
			const heads = await lsRemote(ctx.actor, ctx.repo.did, "refs/heads/");
			return [
				heads["refs/heads/main"] === upstreamHead,
				`it is at ${heads["refs/heads/main"]}`
			];
		});
	})
	.reload()
	.sees(not(syncFork));

const migrate = where("the migrate page", () => "/repo/migrate");
const stubRepo = "https://github.tngl.boltless.dev/octostub/fresh.git";
const gitUrlMethod = within(component("MethodPicker"), testid("select", { value: "url" }));
const gitUrlField = testid("url");
const importName = testid("repoConfigName");
const fetchDetails = testid("fetchDetails");
const startMigration = testid("importUrl");

const goToMigrate = async (ctx: Ctx) => {
	await ctx.page.goto(migrate.path(ctx));
	await ctx.settle();
};

let imported = "";
const pickImportName = async () => {
	imported = `e2e-${stamp()}`;
};

for (const [what, url] of [
	["a plain http git url", "http://example.com/some/repository.git"],
	["a local address", "https://127.0.0.1/some/repository.git"]
]) {
	flow(`the import form refuses ${what}`)
		.actor("owner")
		.member()
		.open(page.profile)
		.step("open the migrate page", goToMigrate)
		.click(gitUrlMethod)
		.fill(gitUrlField, url)
		.click(fetchDetails)
		.sees(testid("errorAlert"));
}

// the first migration's grant goes through the pds login page
const grantTheMigrator = async (ctx: Ctx) => {
	await ctx.page.waitForURL((url) => url.host.startsWith("pds."));
	await ctx.page.locator("input[type=password]").fill(config.password);
	await ctx.page.getByRole("button", { name: "Sign in", exact: true }).click();
	await ctx.page.getByRole("button", { name: "Authorize", exact: true }).click();
	await ctx.page.waitForURL((url) => url.origin === config.webUrl);
	await ctx.settle();
};

const fetched = testid("remoteBranchNotice");
// without a grant the git url form asks for one with this button instead of redirecting
const authorizeInline = testid("authorizeMigrator");

flow("coming back from the migrator grant restores the git url draft")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("open the migrate page", goToMigrate)
	.click(gitUrlMethod)
	.fill(gitUrlField, stubRepo)
	.click(fetchDetails)
	.sees(fetched)
	.fill(importName, "saved-import-name")
	.click(startMigration)
	.click(authorizeInline)
	.step("grant the migrator access", grantTheMigrator)
	.step("the git url draft is ready to submit", async (ctx) => {
		await expect(gitUrlField.locate(ctx.page, ctx)).toHaveValue(stubRepo);
		await expect(importName.locate(ctx.page, ctx)).toHaveValue("saved-import-name");
		await expect(startMigration.locate(ctx.page, ctx)).toBeEnabled();
	});

const mirrorHas = (branch: string) => mirrorLists("Branches", branch, true);

const repoOnBobbin = (name: string) => async (ctx: Ctx) => {
	const found = await until(`bobbin should know the imported repo ${name}`, 60_000, async () => {
		const { status, body } = await bobbin.repoByName(ctx.actor.did, name);
		return [status === 200, `getRepoByName answered ${status}`, body];
	});
	// the uri authority of a manifest is the repo did
	const did = partsOf(found.uri).repo;
	ctx.adoptRepo({ did, name });
};

const stubBranchOnKnot = async (ctx: Ctx) =>
	until(`the knot should list main on ${ctx.repo.did}`, 60_000, async () => {
		const heads = await lsRemote(ctx.actor, ctx.repo.did, "refs/heads/").catch(() => ({}));
		return [Object.keys(heads).includes("refs/heads/main"), `it lists ${Object.keys(heads)}`];
	});

// the page is the only place a failed migration says why
const migrationFinishes = async (ctx: Ctx) => {
	test.setTimeout(240_000);
	await until(`the migration of ${imported} should finish`, 120_000, async () => {
		const said = (await ctx.page.locator("[data-testid=migrationRows]").allInnerTexts())
			.join(" | ")
			.replace(/\s+/g, " ");
		if (/Failed/.test(said))
			throw new Error(`the migration of ${imported} failed, the page said: ${said}`);
		return [/\bDone\b/.test(said), `the page said: ${said}`];
	});
};

flow("importing a repo from a git url brings its files over")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("pick a name", pickImportName)
	.step("open the migrate page", goToMigrate)
	.click(gitUrlMethod)
	.fill(gitUrlField, stubRepo)
	.click(fetchDetails)
	.sees(fetched)
	.fill(importName, () => imported)
	.click(startMigration)
	.click(authorizeInline)
	.step("grant the migrator access", grantTheMigrator)
	.click(startMigration)
	.sees(testid("migrationStartedText"))
	.step("the migration finishes", migrationFinishes)
	.step("bobbin knows the new repo", async (ctx) => repoOnBobbin(imported)(ctx))
	.step("the knot has the stub's branch", stubBranchOnKnot)
	.step("bobbin's mirror lists it too", mirrorHas("main"))
	.open(page.repo)
	.sees(exactLink("README.md"))
	.sees(exactLink("src"));

const connectGitHub = testid("connectGithub");
const authorizeMigrator = testid("authorize");
const pickStubRepo = testid("repoRowCheckbox", { repo: "octostub/hello" });
const migrateOne = testid("migrate");

flow("importing a repo from github brings its files over")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("the repo to bring over", async () => {
		imported = "hello";
	})
	.step("open the migrate page", goToMigrate)
	.click(connectGitHub)
	.sees(testid("githubConnectedStatus"))
	.click(authorizeMigrator)
	.step("grant the migrator access", grantTheMigrator)
	.step("search for the stub repo", async (ctx) => {
		await ctx.page.getByRole("button", { name: "Search repositories" }).click();
		await ctx.page.getByRole("textbox", { name: "Search repositories" }).fill("hello");
	})
	.click(pickStubRepo)
	.click(migrateOne)
	.sees(testid("migrationStartedText"))
	.checkpoint("the migration started")
	.step("the migration finishes", migrationFinishes)
	.step("bobbin knows the new repo", async (ctx) => repoOnBobbin(imported)(ctx))
	.step("the knot has the stub's branch", stubBranchOnKnot)
	.step("bobbin's mirror lists it too", mirrorHas("main"))
	.open(page.repo)
	.sees(exactLink("README.md"))
	.sees(exactLink("hello.txt"));

const helloRepo = "https://github.tngl.boltless.dev/octostub/hello.git";
const unfetchableRepo = "https://github.tngl.boltless.dev/octostub/unfetchable.git";
const hiddenReason = "the import from the source didn't finish; the repo owner can see details";

const importSays = (wanted: string) => async (ctx: Ctx) =>
	until(`the knot should say the import is ${wanted}`, 60_000, async () => {
		const { status, body } = await importStatus(ctx.repo.did);
		return [
			status === 200 && body?.status === wanted,
			`it answered ${status} ${JSON.stringify(body)}`
		];
	});

const reasons = new WeakMap<Ctx, string>();

const ownerReadsWhatWentWrong = async (ctx: Ctx) => {
	const { status, body } = await importStatus(ctx.repo.did, ctx.actor);
	expect(status, JSON.stringify(body)).toBe(200);
	expect(body.status).toBe("failed");
	expect(body.reason, "the owner should read what went wrong").toBeTruthy();
	expect(body.reason).not.toBe(hiddenReason);
	reasons.set(ctx, body.reason);
};

const everyoneElseReadsTheHiddenReason = async (ctx: Ctx) => {
	const asked = { "an anonymous caller": undefined, "a stranger": seeded.charlie };
	for (const [who, account] of Object.entries(asked)) {
		const { status, body } = await importStatus(ctx.repo.did, account);
		expect(status, `${who}: ${JSON.stringify(body)}`).toBe(200);
		expect(body, who).toEqual({ status: "failed", reason: hiddenReason });
	}
};

const unknownRepoIsNotFound = async () => {
	const { status, body } = await importStatus("did:plc:e2enotarepoanywhereaaaaa");
	expect(status, JSON.stringify(body)).toBe(404);
	expect(body.error).toBe("RepoNotFound");
};

const importFailed = text(/The import from .* failed\./);
const askTheOperator = text("Ask your knot operator for support.");
const ownersReason = target("the reason the owner read from the knot", (tab, ctx) =>
	tab.getByText(reasons.get(ctx) ?? "no reason was read")
);

const seesTheFixedBanner = (flow: Flow) =>
	flow
		.sees(importFailed)
		.sees(askTheOperator)
		.sees(not(ownersReason))
		.sees(not(text(hiddenReason)));

flow("an import that lands says so on the knot")
	.actor("owner")
	.repo({ importFrom: helloRepo })
	.step("the knot says the import is present", importSays("present"))
	.step("an anonymous caller reads it the same, with no reason", async (ctx) => {
		expect((await importStatus(ctx.repo.did)).body).toEqual({ status: "present" });
	})
	.step("bobbin's mirror lists main", mirrorHas("main"))
	.open(page.repo)
	.sees(exactLink("hello.txt"))
	.sees(not(importFailed));

flow(
	"a failed import tells only its owner what went wrong, the page asks everyone to ask their knot operator"
)
	.actor("owner")
	.repo({ importFrom: unfetchableRepo })
	.step("the knot gives up on the import", importSays("failed"))
	.step("the owner reads what went wrong", ownerReadsWhatWentWrong)
	.step(
		"an anonymous caller and a stranger read the hidden reason",
		everyoneElseReadsTheHiddenReason
	)
	.step("the knot doesn't know an unknown repo", unknownRepoIsNotFound)
	.open(page.repo)
	.use(seesTheFixedBanner)
	.actor(seeded.charlie)
	.open(page.repo)
	.use(seesTheFixedBanner)
	.step("signs out", forgetTheLogin)
	.open(page.repo)
	.use(seesTheFixedBanner);
