import { expect, test } from "@playwright/test";

import { knotRecord } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	button,
	type Ctx,
	declarationId,
	dialogButton,
	exactLink,
	field,
	flow,
	git,
	hydrant,
	knot,
	knotCopy,
	manifestId,
	nameField,
	not,
	openDelete,
	page,
	pds,
	placeholder,
	refsId,
	refusal,
	target,
	text,
	through,
	where
} from "../harness/flow";
import { lsRemote, push } from "../harness/git";
import { partsOf, selfUri, stamp, until } from "../harness/net";
import { base, manifestOf, mirrorLists, recall, remember } from "../harness/shared";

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
	.fill(field("Repository name"), () => made)
	.fill(placeholder("A brief description of your project..."), "made by the form")
	.click(button("Create repository"))
	.traceNewRepo(() => made, through(pds, hydrant, bobbin))
	.follow(manifestId, through(knotCopy, hydrant, bobbin))
	.step("the manifest names the declaration and carries the description", async (ctx) => {
		expect(await manifestOf(ctx)).toMatchObject({
			declaration: { owner: ctx.actor.did, slug: made },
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

flow("a name the owner already has is refused by the form")
	.actor("owner")
	.repo()

	.open(page.newRepo)
	.fill(field("Repository name"), (ctx) => ctx.repo.name)
	.click(button("Create repository"))
	.sees(
		target("the duplicate name error", (tab, ctx) =>
			tab.getByText(
				`A repository named "${ctx.repo.name}" already exists in your account. Choose another name.`
			)
		)
	)
	.at(page.newRepo);

const typedName = target("the name field in the delete dialog", (tab, ctx) =>
	tab.getByRole("dialog").getByPlaceholder(ctx.repo.name)
);

flow("the delete dialog forgets a name you typed and cancelled")
	.actor("owner")
	.repo()

	.open(page.settings)
	.click(openDelete)
	.fill(typedName, (ctx) => ctx.repo.name)
	.click(dialogButton("Cancel"))
	.click(openDelete)
	.step("the name field is empty again", async (ctx) => {
		await expect(typedName.locate(ctx.page, ctx)).toHaveValue("");
	})
	.step("the delete button is disabled again", async (ctx) => {
		await expect(dialogButton("Delete repository").locate(ctx.page, ctx)).toBeDisabled();
	});

flow("a repo nobody pushed to says it is empty")
	.actor("owner")
	.repo()
	.mirrored()
	.open(page.repo)
	.sees(text("This is an empty repository."));

const confirm = target("confirm delete", (tab) =>
	tab.getByRole("dialog").getByRole("button", { name: "Delete repository" })
);

flow("deleting a repo")
	.actor("owner")
	.repo()

	.open(page.settings)
	.click(button("Delete repository"))
	.fill(nameField, (ctx) => ctx.repo.name)
	.click(confirm)
	.sends(declarationId, pds, (ctx) => ({ rkey: ctx.repo.name }), "delete")
	.trace(declarationId, through(pds, hydrant, bobbin))
	.step("the knot has dropped the repo", async (ctx) =>
		expect(await knotRecord(selfUri(ctx.repo.did, manifestId.nsid))).toBeUndefined()
	)
	.at(page.profile);

const forkForm = where("the fork form", (ctx) => `${ctx.repo.path}/fork`);
const forkLink = exactLink("Fork");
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
	.click(button("Fork repository"))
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
	.sees(text("forked from"))
	.sees(exactLink(() => `${upstreamOfFork.handle}/${upstreamOfFork.name}`));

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
		upstreamHead = await push(
			recall(ctx, "owner"),
			upstreamOfFork.did,
			{ "later.txt": "pushed after the fork\n" },
			{ branch: "main" }
		);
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
const gitUrlMethod = target("the Git URL method", (tab) =>
	tab.getByRole("button", { name: /Git URL/ })
);
const gitUrlField = target("the git repository url field", (tab) =>
	tab.getByLabel("Git repository URL")
);
const importName = target("the name field of the import", (tab) =>
	tab.getByLabel("Name", { exact: true })
);
const fetchDetails = button("Fetch repository details");
const startMigration = button("Migrate repository");

// this page polls forever, so .open() would never go idle
const goToMigrate = async (ctx: Ctx) => {
	await ctx.page.goto(migrate.path(ctx), { waitUntil: "load" });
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
		.sees(
			refusal(
				"Use a public HTTPS URL without credentials, query, fragment, or local address."
			)
		);
}

// the first migration's grant goes through the pds login page
const grantTheMigrator = async (ctx: Ctx) => {
	await ctx.page.waitForURL((url) => url.host.startsWith("pds."));
	await ctx.page.locator("input[type=password]").fill(config.password);
	await ctx.page.getByRole("button", { name: "Sign in", exact: true }).click();
	await ctx.page.getByRole("button", { name: "Authorize", exact: true }).click();
	await ctx.page.waitForURL((url) => url.origin === config.webUrl);
};

const fetched = text("Default branch on the remote");

flow("coming back from the migrator grant shows the git url form again")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("open the migrate page", goToMigrate)
	.click(gitUrlMethod)
	.fill(gitUrlField, stubRepo)
	.click(fetchDetails)
	.sees(fetched)
	.click(startMigration)
	.step("grant the migrator access", grantTheMigrator)
	.sees(gitUrlField);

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
		const said = (await ctx.page.locator("[aria-live=polite]").allInnerTexts())
			.join(" | ")
			.replace(/\s+/g, " ");
		if (/Failed/.test(said))
			throw new Error(`the migration of ${imported} failed, the page said: ${said}`);
		return [
			(await exactLink(imported).locate(ctx.page, ctx).count()) > 0,
			`the page said: ${said}`
		];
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
	.step("grant the migrator access", grantTheMigrator)
	.click(gitUrlMethod)
	.sees(startMigration)
	.click(startMigration)
	.sees(text("Repository migration has successfully started"))
	.step("the migration finishes", migrationFinishes)
	.step("bobbin knows the new repo", async (ctx) => repoOnBobbin(imported)(ctx))
	.step("the knot has the stub's branch", stubBranchOnKnot)
	.step("bobbin's mirror lists it too", mirrorHas("main"))
	.open(page.repo)
	.sees(exactLink("README.md"))
	.sees(exactLink("src"));

const connectGitHub = target("the connect to github link", (tab) =>
	tab.getByRole("link", { name: "Connect to your GitHub account" })
);
const authorizeMigrator = button("Authorize the migrator");
const pickStubRepo = target("the checkbox of the stub's hello repo", (tab) =>
	tab.getByRole("checkbox", { name: "Select octostub/hello" })
);
const migrateOne = button("Migrate 1 repo");

flow("importing a repo from github brings its files over")
	.actor("owner")
	.member()
	.open(page.profile)
	.step("the repo to bring over", async () => {
		imported = "hello";
	})
	.step("open the migrate page", goToMigrate)
	.click(connectGitHub)
	.sees(text("Connected"))
	.click(authorizeMigrator)
	.step("grant the migrator access", grantTheMigrator)
	.click(pickStubRepo)
	.click(migrateOne)
	.sees(text("Repository migration has successfully started"))
	.checkpoint("the migration started")
	.step("the migration finishes", migrationFinishes)
	.step("bobbin knows the new repo", async (ctx) => repoOnBobbin(imported)(ctx))
	.step("the knot has the stub's branch", stubBranchOnKnot)
	.step("bobbin's mirror lists it too", mirrorHas("main"))
	.open(page.repo)
	.sees(exactLink("README.md"))
	.sees(exactLink("hello.txt"));
