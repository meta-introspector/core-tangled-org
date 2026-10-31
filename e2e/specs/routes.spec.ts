import { expect } from "@playwright/test";
import { fetch as undiciFetch } from "undici";

import { config } from "../harness/config";
import {
	type Ctx,
	flow,
	link,
	not,
	page,
	starId,
	target,
	testid,
	through,
	pds,
	where,
	within
} from "../harness/flow";
import { dispatcher, get, stamp, until, xrpc } from "../harness/net";
import { bobbin, hydrant, spindle } from "../harness/services";
import { serviceDo } from "../harness/api";
import { base, pipelineFor, recall, remember, workflow, workflowPath } from "../harness/shared";
import { delivers, dropsHook, hookId, hookOn } from "../harness/webhooks";

const shas = new WeakMap<Ctx, Record<string, string>>();
const markPush = (name: string) => async (ctx: Ctx) => {
	shas.set(ctx, { ...shas.get(ctx), [name]: ctx.pushed.sha });
};
const shaOf = (ctx: Ctx, name: string) => {
	const sha = shas.get(ctx)?.[name];
	if (!sha) throw new Error(`no push was marked ${name}`);
	return sha;
};

const commitLink = (name: string) =>
	target(`the link to commit ${name}`, (tab, ctx) =>
		tab.locator(`main a[href$="/commit/${shaOf(ctx, name)}"]`).first()
	);
const linkedCommits = (ctx: Ctx) =>
	ctx.page
		.locator('[data-testid="commitHref"]')
		.evaluateAll((links) => links.map((link) => link.getAttribute("href") ?? ""));

const answers = (status: number, path: (ctx: Ctx) => string) => async (ctx: Ctx) => {
	const response = await ctx.page.goto(path(ctx));
	expect(response?.status(), `${path(ctx)} should answer ${status}`).toBe(status);
};

const diffed = (path: string) => testid("diffFileName", { path });

flow("a pushed commit's page lists the files it changed and nothing else")
	.actor("owner")
	.repo()
	.push(base)
	.push({ "e2e/one.txt": "one\n", "e2e/two.txt": "two\n" })
	.step("mark the commit", markPush("change"))
	.mirrored()
	.open(where("the commit page", (ctx) => `${ctx.repo.path}/commit/${shaOf(ctx, "change")}`))
	.sees(diffed("e2e/one.txt"))
	.sees(diffed("e2e/two.txt"))
	.sees(not(diffed("e2e/base.txt")));

flow("a commit's patch download is the commit as a git patch")
	.actor("owner")
	.repo()
	.push(base)
	.push({ "e2e/patched.txt": "patched\n" })
	.step("mark the commit", markPush("patched"))
	.mirrored()
	.open(where("the commit page", (ctx) => `${ctx.repo.path}/commit/${shaOf(ctx, "patched")}`))
	.sees(diffed("e2e/patched.txt"))
	.step("the .patch link answers with the commit as a patch", async (ctx) => {
		const sha = shaOf(ctx, "patched");
		const url = new URL(`${ctx.repo.path}/commit/${sha}.patch`, config.webUrl);
		const served = await ctx.page.request.get(url.toString());
		expect(served.status()).toBe(200);
		const patch = await served.text();
		expect(patch.startsWith(`From ${sha} `), patch).toBe(true);
		expect(patch).toContain("\nSubject: [PATCH] e2e\n");
		expect(patch).toContain("\n+patched\n");
	});

flow("a commit page for a sha the repo doesn't have answers 404")
	.actor("owner")
	.repo()
	.push(base)
	.mirrored()
	.open(page.repo)
	.step(
		"the commit page 404s",
		answers(404, (ctx) => `${ctx.repo.path}/commit/${"0".repeat(64)}`)
	);

flow("the commit log lists every push, newest first")
	.actor("owner")
	.repo()
	.push({ "e2e/first.txt": "first\n" })
	.step("mark the first", markPush("first"))
	.push({ "e2e/second.txt": "second\n" })
	.step("mark the second", markPush("second"))
	.push({ "e2e/third.txt": "third\n" })
	.step("mark the third", markPush("third"))
	.mirrored()
	.open(where("the commit log", (ctx) => `${ctx.repo.path}/commits/main`))
	.sees(commitLink("first"))
	.step("the log is newest first", async (ctx) => {
		const order = ["third", "second", "first"].map((name) => shaOf(ctx, name));
		const listed = (await linkedCommits(ctx))
			.map((href) => href.split("/commit/")[1])
			.filter((sha) => order.includes(sha));
		expect([...new Set(listed)]).toEqual(order);
	});

flow("a file's history lists only the commits that touched it")
	.actor("owner")
	.repo()
	.push({ "e2e/tracked.txt": "one\n" })
	.step("mark the first change", markPush("first"))
	.push({ "e2e/other.txt": "unrelated\n" })
	.step("mark the unrelated change", markPush("other"))
	.push({ "e2e/tracked.txt": "two\n" })
	.step("mark the second change", markPush("second"))
	.mirrored()
	.open(where("the file's history", (ctx) => `${ctx.repo.path}/history/main/e2e/tracked.txt`))
	.sees(commitLink("first"))
	.sees(commitLink("second"))
	.sees(not(commitLink("other")));

const contents = "raw bytes, exactly\n";

flow("a file's raw link serves exactly the pushed bytes")
	.actor("owner")
	.repo()
	.push({ "e2e/raw.txt": contents })
	.mirrored()
	.open(where("the blob page", (ctx) => `${ctx.repo.path}/blob/main/e2e/raw.txt`))
	.sees(target("the raw link", (tab, ctx) => testid("rawHref").locate(tab, ctx).first()))
	.step("the raw link answers with the pushed bytes", async (ctx) => {
		const href = await testid("rawHref").locate(ctx.page, ctx).first().getAttribute("href");
		const served = await ctx.page.request.get(new URL(href!, config.webUrl).toString());
		expect(served.status()).toBe(200);
		expect(await served.text()).toBe(contents);
	});

flow("a branch or a path the repo doesn't have answers 404")
	.actor("owner")
	.repo()
	.push(base)
	.mirrored()
	.open(page.repo)
	.step(
		"a missing branch 404s",
		answers(404, (ctx) => `${ctx.repo.path}/tree/no-such-branch`)
	)
	.step(
		"a missing file 404s",
		answers(404, (ctx) => `${ctx.repo.path}/blob/main/e2e/no-such-file.txt`)
	);

flow("a user or a repo that doesn't exist answers 404")
	.actor("owner")
	.repo()
	.open(page.repo)
	.step(
		"a missing user 404s",
		answers(404, () => `/nobody-${stamp()}.pds.tngl.boltless.dev`)
	)
	.step(
		"a missing repo of a real user 404s",
		answers(404, (ctx) => `/${ctx.actor.handle}/no-such-repo-${stamp()}`)
	);

const permalink = (rest: string) =>
	where(`the repo's did permalink${rest}`, (ctx) => `/${ctx.repo.did}${rest}`);
const inRepo = (rest: string) => where(`the repo${rest}`, (ctx) => `${ctx.repo.path}${rest}`);

const redirectsOnceToRepo = (rest: string) => async (ctx: Ctx) => {
	const url = `${config.webUrl}${permalink(rest).path(ctx)}`;
	const res = await undiciFetch(url, { dispatcher, redirect: "manual" });
	await res.arrayBuffer();
	expect([res.status, res.headers.get("location")]).toEqual([307, inRepo(rest).path(ctx)]);
};

flow("a repo's did permalink opens the repo, with any path after it")
	.actor("owner")
	.repo()
	.push(base)
	.mirrored()
	.open(permalink(""))
	.at(page.repo)
	.open(permalink("/issues"))
	.at(page.issues)
	.open(permalink("/tree/main/e2e"))
	.at(inRepo("/tree/main/e2e"))
	.sees(link("base.txt"))
	.step("the page names the repo url as canonical", async (ctx) => {
		await expect(ctx.page.locator('link[rel="canonical"]')).toHaveAttribute(
			"href",
			`https://tangled.org${ctx.repo.path}/tree/main/e2e`
		);
	})
	.step("the permalink is one redirect to the repo url", redirectsOnceToRepo(""))
	.step("a path under it is one redirect too", redirectsOnceToRepo("/issues/1"));

flow("an account's did opens its profile, and a did nobody has opens nothing")
	.actor("owner")
	.open(where("the actor's did", (ctx) => `/${ctx.actor.did}`))
	.at(page.profile)
	.step("a did nobody has doesn't open a page", async (ctx) => {
		const res = await ctx.page.goto("/did:plc:e2enotarepoanywhereaaaaa");
		expect(res?.status()).toBeGreaterThanOrEqual(400);
		expect(ctx.page.url()).toBe(`${config.webUrl}/did:plc:e2enotarepoanywhereaaaaa`);
	});

const finished = new WeakMap<Ctx, { name?: string; id: string; status: string }>();

flow("the pipelines page shows the push's workflow in the status spindle ended it in")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ ...base, [workflowPath]: workflow })
	.step(
		"spindle has a pipeline for the push",
		pipelineFor("push", (ctx) => ctx.pushed.sha)
	)
	.step("spindle finishes the workflow", async (ctx) => {
		finished.set(ctx, await spindle.finishedWorkflow(ctx.repo.did, ctx.pushed.sha));
	})
	.open(where("the pipelines page", (ctx) => `${ctx.repo.path}/pipelines`))
	.sees(
		target("the push's commit on a pipeline card", (tab, ctx) =>
			tab.locator(`[data-testid="commitHref"][href$="/commit/${ctx.pushed.sha}"]`).first()
		)
	)
	.click(
		target("the pipeline's workflows", (tab, ctx) =>
			testid("dropdown").locate(tab, ctx).first()
		)
	)
	.sees(
		target("the workflow in spindle's final status", (tab, ctx) => {
			const done = finished.get(ctx)!;
			return testid("workflowName", { name: done.name ?? done.id, status: done.status })
				.locate(tab, ctx)
				.first();
		})
	);

flow("the deliveries page lists what the receiver got")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("a webhook for pushes", hookOn(["push"]))
	.push(base)
	.step(
		"the receiver got the push and spindle logged it",
		delivers(
			"push",
			(ctx) => `Tangled-Hook/${ctx.pushed.sha.slice(0, 7)}`,
			() => {}
		)
	)
	.open(
		where(
			"the hook's deliveries",
			(ctx) => `${ctx.repo.path}/settings/hooks/${hookId(ctx)}/deliveries`
		)
	)
	.sees(testid("delivery", { event: "push", success: "true" }))
	.step("take the webhook away", dropsHook);

flow("the stars page lists who starred the repo")
	.actor("owner")
	.repo()
	.actor("fan")
	.step("remember the fan", remember("fan"))
	.open(page.repo)
	.click(testid("star", { starred: "false" }))
	.trace(starId, through(pds, hydrant, bobbin))
	.actor("owner")
	.open(where("the stars page", (ctx) => `${ctx.repo.path}/stars`))
	.sees(
		target("the fan on the stars page", (tab, ctx) =>
			tab.locator(`a[href="/${recall(ctx, "fan").handle}"]`).first()
		)
	);

const deliberiAud = `did:web:${new URL(config.deliberiUrl).host}`;
const emailsOf = async (ctx: Ctx) => {
	const reply = await serviceDo(
		ctx.actor,
		config.deliberiUrl,
		deliberiAud,
		"org.tangled.temp.account.listEmails"
	);
	expect(reply.status, `deliberi answered ${JSON.stringify(reply.body)}`).toBe(200);
	return (reply.body.emails ?? []) as { address: string; verified?: boolean }[];
};
const addresses = new WeakMap<Ctx, string>();
const emailsNew = where("the add email form", () => "/settings/emails/new");

flow("an added email is kept unverified, and adding it again keeps one")
	.actor("mailer")
	.step("pick an address", async (ctx) => {
		addresses.set(ctx, `e2e-${stamp()}@pds.tngl.boltless.dev`);
	})
	.open(emailsNew)
	.fill(testid("email"), (ctx) => addresses.get(ctx)!)
	.click(testid("send"))
	.step("deliberi keeps it unverified", async (ctx) => {
		await until("deliberi should list the address", 10_000, async () => {
			const kept = (await emailsOf(ctx)).filter((one) => one.address === addresses.get(ctx));
			return [kept.length === 1 && !kept[0].verified, `it lists ${JSON.stringify(kept)}`];
		});
	})
	.open(emailsNew)
	.fill(testid("email"), (ctx) => addresses.get(ctx)!)
	.click(testid("send"))
	.step("deliberi still has it once", async (ctx) => {
		const kept = (await emailsOf(ctx)).filter((one) => one.address === addresses.get(ctx));
		expect(kept).toHaveLength(1);
	});

const orgs = new WeakMap<Ctx, string>();
const orgHandle = (ctx: Ctx) => `${orgs.get(ctx)}.tranquil.tngl.boltless.dev`;
const resolves = async (handle: string) =>
	(
		await get(
			xrpc("https://tranquil.tngl.boltless.dev", "com.atproto.identity.resolveHandle", {
				handle
			})
		)
	).status === 200;

flow("a new organization gets its own account, and deleting it takes the account away")
	.actor("org")
	.step("pick the org's name", async (ctx) => {
		orgs.set(ctx, `org${stamp()}`.slice(0, 20));
	})
	.open(where("the new organization form", () => "/organizations/new"))
	.fill(testid("organizationHandle"), (ctx) => orgs.get(ctx)!)
	.click(testid("submit"))
	.step("the form lands on the org's welcome", async (ctx) => {
		await expect(ctx.page).toHaveURL(new RegExp(`/organizations/${orgHandle(ctx)}/welcome`), {
			timeout: 15_000
		});
	})
	.step("the org's handle resolves", async (ctx) => {
		expect(await resolves(orgHandle(ctx))).toBe(true);
	})
	.open(where("the org's settings", (ctx) => `/${orgHandle(ctx)}/settings`))
	.click(testid("openDeleteConfirm"))
	.click(within(testid("deleteConfirm"), testid("confirm")))
	.step("the org's handle no longer resolves", async (ctx) => {
		await until("the org account should be gone", 15_000, async () => [
			!(await resolves(orgHandle(ctx))),
			"it still resolves"
		]);
	});

const needle = `zq${stamp()}`;

flow("a repo's own search finds a word pushed to it")
	.actor("owner")
	.repo()
	.push({ "e2e/needle.txt": `${needle}\n` })
	.mirrored()
	.open(where("the repo's search", (ctx) => `${ctx.repo.path}/search?q=${needle}`))
	.sees(
		target("the file with the word", (tab) =>
			tab.locator('[data-testid="fileHref"][href*="e2e/needle.txt"]').first()
		)
	);
