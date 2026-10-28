import { expect, test } from "@playwright/test";

import { spindleGet, spindlePost } from "../harness/api";
import { config } from "../harness/config";
import {
	type Ctx,
	type Target,
	bobbin,
	flow,
	hydrant,
	knot,
	manifestId,
	not,
	saveButton,
	settingsAt,
	through,
	target,
	testid,
	text,
	where,
	within
} from "../harness/flow";
import { get, stamp, until, xrpc } from "../harness/net";
import { saveFor, spindle } from "../harness/services";
import { WEBHOOKS } from "../harness/webhooks";
import {
	acceptConfirm,
	finished,
	manifestOf,
	pipelineFor,
	saveFinishes,
	workflow,
	workflowPath
} from "../harness/shared";

flow("pushing a workflow makes a pipeline for the push")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step(
		"spindle has a pipeline for the push",
		pipelineFor("push", (ctx) => ctx.pushed.sha)
	);

const runs = new WeakMap<Ctx, Awaited<ReturnType<typeof spindle.finishedRun>>>();
const succeeds = async (ctx: Ctx) => {
	const run = await spindle.finishedRun(ctx.repo.did, ctx.pushed.sha);
	runs.set(ctx, run);
	expect(run.workflow.status, JSON.stringify(run.workflow)).toBe("success");
};
const finishedWorkflow = where("the finished workflow", (ctx) => {
	const { pipeline, workflow } = runs.get(ctx)!;
	return `${ctx.repo.path}/pipelines/${pipeline}/workflow/${workflow.id}`;
});
// the dummy engine prints each step as "$ <command>"
const loggedCommand = text('$ echo "build ok"');

// without s3 the archive is the log file itself, so removing it loses the log
flow("a finished workflow's log still shows once spindle has archived it")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("spindle runs the workflow to success", succeeds)
	.open(finishedWorkflow)
	.sees(loggedCommand)
	.reload()
	.sees(loggedCommand);

const retryButton = testid("retryPipeline");
// the retry lands on the new run. spindle lists it beside the first for the same commit
const ranAgain = (ctx: Ctx) =>
	until("spindle should list the retried run", 30_000, async () => {
		const { status, body } = await get(
			xrpc(config.spindleUrl, "org.tangled.ci.queryPipelines", {
				repo: ctx.repo.did,
				commits: ctx.pushed.sha
			})
		);
		const ids: string[] = (body.pipelines ?? []).map((p: { id: string }) => p.id);
		const first = runs.get(ctx)!.pipeline;
		const landed = ids.find(
			(id) => id !== first && ctx.page.url().includes(`/pipelines/${id}/`)
		);
		return [
			ids.length === 2 && Boolean(landed),
			`it answered ${status} with ${ids.join(", ")}`
		];
	});

flow("retrying a finished pipeline runs it again and opens the new run")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("spindle runs the workflow to success", succeeds)
	.open(finishedWorkflow)
	.click(retryButton)
	.step("the page moves to a second run of the commit", ranAgain)
	.sees(loggedCommand);

flow("someone without push access can't retry a pipeline")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("spindle runs the workflow to success", succeeds)
	.actor("author")
	.open(finishedWorkflow)
	.sees(loggedCommand)
	.sees(not(retryButton));

const pipelineOf = (repo: string, pipeline: string) =>
	get(xrpc(config.spindleUrl, "org.tangled.ci.getPipeline", { repo, pipeline }));
const logsOf = (repo: string, pipeline: string) =>
	get(xrpc(config.spindleUrl, "org.tangled.ci.subscribePipelineLogs", { repo, pipeline }));
const firstRepo = new WeakMap<Ctx, string>();

flow("a pipeline isn't found under a repo it doesn't belong to")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("spindle runs the workflow to success", succeeds)
	.step("spindle answers for the pipeline under its own repo", async (ctx) => {
		firstRepo.set(ctx, ctx.repo.did);
		const reply = await pipelineOf(ctx.repo.did, runs.get(ctx)!.pipeline);
		expect(reply.status, JSON.stringify(reply.body)).toBe(200);
	})
	.repo({ spindle: config.spindleDid })
	.rejects(
		"reading the first repo's pipeline under the second",
		(ctx) => pipelineOf(ctx.repo.did, runs.get(ctx)!.pipeline),
		404
	)
	.rejects(
		"following the first repo's pipeline logs under the second",
		(ctx) => logsOf(ctx.repo.did, runs.get(ctx)!.pipeline),
		404
	)
	.rejects(
		"cancelling the first repo's pipeline under the second",
		(ctx) =>
			spindlePost(ctx.actor, "org.tangled.ci.cancelPipeline", {
				repo: ctx.repo.did,
				pipeline: runs.get(ctx)!.pipeline
			}),
		404
	)
	.step("the pipeline is still the first repo's", async (ctx) => {
		const reply = await pipelineOf(firstRepo.get(ctx)!, runs.get(ctx)!.pipeline);
		expect(reply.status, JSON.stringify(reply.body)).toBe(200);
	});

const cron = `engine: dummy
when:
  - event: schedule
    schedule:
      - cron: "* * * * *"
steps:
  - name: tick
    command: echo tick
`;
interface Listed {
	total: number;
	pipelines: { id: string; commit: string; trigger?: { $type?: string; scheduledAt?: string } }[];
}
const scheduledRun = new WeakMap<Ctx, string>();

// localinfra sets a 1m minimum interval, so one fires within two minutes
flow("a pipeline a cron schedule started is listed and readable")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ ".tangled/workflows/tick.yml": cron })
	.step("leave room for the schedule to come round", async () => {
		test.setTimeout(test.info().timeout + 150_000);
	})
	.step("spindle lists a scheduled pipeline for the head", async (ctx) => {
		const found = await until("spindle should list a scheduled pipeline", 150_000, async () => {
			const { status, body } = await get(
				xrpc(config.spindleUrl, "org.tangled.ci.queryPipelines", {
					repo: ctx.repo.did,
					triggers: "org.tangled.ci.trigger.schedule"
				})
			);
			const listed = body as Listed;
			const run = (listed.pipelines ?? []).find((p) => p.commit === ctx.pushed.sha);
			return [
				Boolean(run),
				`it answered ${status}, counted ${listed.total} and listed ${listed.pipelines?.length}`,
				run
			];
		});
		expect(found.trigger?.scheduledAt).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:00Z$/);
		scheduledRun.set(ctx, found.id);
	})
	.step("spindle reads the scheduled pipeline back", async (ctx) => {
		const reply = await get(
			xrpc(config.spindleUrl, "org.tangled.ci.getPipeline", {
				repo: ctx.repo.did,
				pipeline: scheduledRun.get(ctx)!
			})
		);
		expect(reply.status, JSON.stringify(reply.body)).toBe(200);
		expect(reply.body.trigger.$type).toBe("org.tangled.ci.trigger.schedule");
	});

const hooks = settingsAt("hooks");
const newHook = settingsAt("hooks/new");
const pipelines = settingsAt("pipelines");
const newSecret = settingsAt("pipelines/secrets/new");

const landsOn = (what: string, at: (ctx: Ctx) => string) => (ctx: Ctx) =>
	finished(
		ctx,
		what,
		expect(ctx.page).toHaveURL(`${config.webUrl}${at(ctx)}`, { timeout: 8000 })
	);

const SECRETS = "org.tangled.secret";

let hookUrl = "";
let hookId = "";
const pickHook = async () => {
	hookUrl = `https://example.com/e2e/${stamp()}`;
};
const deleteHook = testid("confirmDelete");
const newHookLink = testid("newWebhook");
// hookUrl gets picked per run, so the selector can't be built at load time
const lazily = (label: string, make: () => Target): Target =>
	target(label, (page, ctx) => make().locate(page, ctx));
const hookRow = lazily("webhook row", () => testid("webhookRow", { url: hookUrl }));
const hookSwitch = lazily("webhook switch", () => testid("webhookSwitch", { url: hookUrl }));

interface Hook {
	id: string;
	url: string;
	events: string[];
	active: boolean;
}
const listHooks = (ctx: Ctx) =>
	spindleGet(ctx.actor, `${WEBHOOKS}.listWebhooks`, { repo: ctx.repo.did });
const hooksOnSpindle = async (ctx: Ctx) => {
	const reply = await listHooks(ctx);
	expect(reply.status, `spindle answered ${JSON.stringify(reply.body)}`).toBe(200);
	return (reply.body.webhooks ?? []) as Hook[];
};
// spindle takes a while to learn a new repo, so the list is polled
const spindleHooks = (what: string, ok: (hooks: Hook[]) => boolean) => async (ctx: Ctx) => {
	await until(`spindle should list ${what}`, 10_000, async () => {
		const reply = await listHooks(ctx);
		return [
			reply.status === 200 && ok(reply.body?.webhooks ?? []),
			`it answered ${reply.status} ${JSON.stringify(reply.body)}`
		];
	});
};
const makeHook = async (ctx: Ctx) => {
	const made = await spindlePost(ctx.actor, `${WEBHOOKS}.createWebhook`, {
		repo: ctx.repo.did,
		url: hookUrl,
		events: ["push"],
		active: true
	});
	expect(made.status, `spindle refused the webhook: ${JSON.stringify(made.body)}`).toBe(200);
	hookId = made.body.id;
};
const dropHook = async (ctx: Ctx) => {
	await spindlePost(ctx.actor, `${WEBHOOKS}.deleteWebhook`, {
		repo: ctx.repo.did,
		webhook: hookId
	});
};

flow("adding a webhook lists it under hooks")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("pick the payload url", pickHook)

	.open(hooks)
	.sees(newHookLink)
	.click(newHookLink)
	.at(newHook)
	.fill(testid("draftUrl"), () => hookUrl)
	.click(testid("add"))
	.step(
		"the form finishes on the hooks list",
		landsOn("the webhook was not added", (ctx) => `${ctx.repo.path}/settings/hooks`)
	)
	.sees(hookRow)
	.step(
		"spindle lists it for push events, switched on",
		spindleHooks("the new webhook", (listed) =>
			listed.some((one) => one.url === hookUrl && one.active && one.events.join() === "push")
		)
	)
	.reload()
	.sees(hookRow)
	.step("take the webhook away", async (ctx) => {
		hookId = (await hooksOnSpindle(ctx)).find((one) => one.url === hookUrl)!.id;
		await dropHook(ctx);
	});

flow("deleting a webhook takes it off the list and off the spindle")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("pick the payload url", pickHook)
	.step("make a webhook on the spindle", makeHook)

	.open(hooks)
	.sees(hookRow)
	.step("accept the confirm", acceptConfirm)
	.sees(deleteHook)
	.click(deleteHook)
	.sees(not(hookRow))
	.step(
		"spindle lists no webhook",
		spindleHooks("no webhook", (listed) => listed.length === 0)
	)
	.reload()
	.sees(not(hookRow))
	.sees(testid("settingsEmpty"));

flow("switching a webhook off keeps it listed and inactive")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("pick the payload url", pickHook)
	.step("make a webhook on the spindle", makeHook)

	.open(hooks)
	.sees(hookRow)
	.step("it starts switched on", async (ctx) => {
		await expect(hookSwitch.locate(ctx.page, ctx)).toBeChecked();
	})
	.sees(hookSwitch)
	.click(hookSwitch)
	.step("the switch goes off", async (ctx) => {
		await expect(hookSwitch.locate(ctx.page, ctx)).not.toBeChecked();
	})
	.step(
		"spindle keeps it, inactive",
		spindleHooks("the webhook switched off", (listed) =>
			listed.some((one) => one.url === hookUrl && !one.active)
		)
	)
	.reload()
	.sees(hookRow)
	.step("it is still off after a reload", async (ctx) => {
		await expect(hookSwitch.locate(ctx.page, ctx)).not.toBeChecked();
	})
	.step("take the webhook away", dropHook);

let secretKey = "";
const pickSecret = async () => {
	secretKey = `E2E_${stamp().toUpperCase()}`;
};
const deleteSecret = testid("drop");
const addSecretLink = testid("addSecret");
const secretRow = lazily("secret row", () => testid("secretName", { key: secretKey }));
const secretsOnSpindle =
	(what: string, ok: (keys: string[], who: string[]) => boolean) => async (ctx: Ctx) => {
		await until(`spindle should list ${what}`, 10_000, async () => {
			const reply = await spindleGet(ctx.actor, `${SECRETS}.listSecrets`, {
				repo: ctx.repo.did
			});
			const secrets = (reply.body?.secrets ?? []) as { key: string; createdBy: string }[];
			return [
				reply.status === 200 &&
					ok(
						secrets.map((one) => one.key),
						secrets.map((one) => one.createdBy)
					),
				`it answered ${reply.status} ${JSON.stringify(reply.body)}`
			];
		});
	};
const makeSecret = async (ctx: Ctx) => {
	const made = await spindlePost(ctx.actor, `${SECRETS}.addSecret`, {
		repo: ctx.repo.did,
		key: secretKey,
		value: "hunter2"
	});
	expect(made.status, `spindle refused the secret: ${JSON.stringify(made.body)}`).toBe(200);
};
const dropSecret = async (ctx: Ctx) => {
	await spindlePost(ctx.actor, `${SECRETS}.removeSecret`, { repo: ctx.repo.did, key: secretKey });
};

flow("adding a pipeline secret lists it under pipelines")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("pick the secret's name", pickSecret)

	.open(pipelines)
	.sees(addSecretLink)
	.click(addSecretLink)
	.at(newSecret)
	.fill(testid("name"), () => secretKey)
	.fill(testid("secretValue"), "hunter2")
	.click(testid("add"))
	.step(
		"the form finishes on the pipelines page",
		landsOn("the secret was not added", (ctx) => `${ctx.repo.path}/settings/pipelines`)
	)
	.sees(secretRow)
	.step("spindle lists it, made by the owner", async (ctx) =>
		secretsOnSpindle(
			"the new secret",
			(keys, who) => keys.includes(secretKey) && who.every((did) => did === ctx.actor.did)
		)(ctx)
	)
	.reload()
	.sees(secretRow)
	.step("take the secret away", dropSecret);

flow("deleting a pipeline secret takes it off the list and off the spindle")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("pick the secret's name", pickSecret)
	.step("make a secret on the spindle", makeSecret)

	.open(pipelines)
	.sees(secretRow)
	.sees(deleteSecret)
	.click(deleteSecret)
	.sees(not(secretRow))
	.step(
		"spindle lists no secret",
		secretsOnSpindle("no secret", (keys) => keys.length === 0)
	)
	.reload()
	.sees(not(secretRow))
	.sees(testid("settingsEmpty"));

const spindleHost = new URL(config.spindleUrl).host;

const saveSpindle = (ctx: Ctx) => saveFor(ctx.actor, { knots: [], spindles: [spindleHost] });

const spindleOption = (name: string) =>
	target(`the ${name} spindle option`, (tab) => tab.getByRole("radio", { name }));
const picked = (name: string) => async (ctx: Ctx) => {
	await expect(spindleOption(name).locate(ctx.page, ctx)).toBeChecked();
};

const manifestSpindle = async (ctx: Ctx) => (await manifestOf(ctx)).spindle as string | undefined;

flow("choosing a spindle in the pipeline settings keeps it after a reload")
	.actor("owner")
	.repo()
	.step("save a spindle for the account", saveSpindle)

	.open(pipelines)
	.step("no spindle is picked", picked("No spindle"))
	.click(spindleOption(spindleHost))
	.click(saveButton)
	.trace(manifestId, through(knot, hydrant, bobbin))
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the manifest names the spindle", async (ctx) => {
		expect(await manifestSpindle(ctx)).toBe(config.spindleDid);
	})
	.reload()
	.step("the spindle stays picked", picked(spindleHost));

flow("removing a repo's spindle in the pipeline settings keeps it removed after a reload")
	.actor("owner")
	.repo({ spindle: config.spindleDid })

	.open(pipelines)
	.step("the spindle is picked", picked(spindleHost))
	.click(spindleOption("No spindle"))
	.click(saveButton)
	.click(within(testid("confirming"), testid("confirm")))
	.trace(manifestId, through(knot, hydrant, bobbin))
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the manifest names no spindle", async (ctx) => {
		expect(await manifestSpindle(ctx)).toBeUndefined();
	})
	.reload()
	.step("no spindle stays picked", picked("No spindle"));
