import { expect } from "@playwright/test";

import { serviceDo } from "../harness/api";
import { type Account, config } from "../harness/config";
import {
	button,
	type Ctx,
	dialogButton,
	flow,
	link,
	not,
	placeholder,
	saveButton,
	settingsAt,
	target,
	text
} from "../harness/flow";
import { stamp, until } from "../harness/net";
import { saveFor } from "../harness/services";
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

const spindleGet = (who: Account, nsid: string, params: Record<string, string>) =>
	serviceDo(who, config.spindleUrl, config.spindleDid, nsid, { params });
const spindlePost = (who: Account, nsid: string, json: object) =>
	serviceDo(who, config.spindleUrl, config.spindleDid, nsid, { json });

const WEBHOOKS = "org.tangled.temp.webhook";
const SECRETS = "org.tangled.secret";

let hookUrl = "";
let hookId = 0;
const pickHook = async () => {
	hookUrl = `https://example.com/e2e/${stamp()}`;
};
const deleteHook = button("Delete");
const newHookLink = link("New webhook");
const hookRow = target("the webhook's url", (tab) => tab.getByText(hookUrl, { exact: true }));
const hookSwitch = target("the webhook's switch", (tab) =>
	tab.getByRole("switch", { name: `Enable ${hookUrl}`, exact: true })
);

interface Hook {
	id: number;
	url: string;
	events: string[];
	active: boolean;
}
const listHooks = (ctx: Ctx) =>
	spindleGet(ctx.actor, `${WEBHOOKS}.listWebhooks`, { repoDid: ctx.repo.did });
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
		repoDid: ctx.repo.did,
		url: hookUrl,
		events: ["push"],
		active: true
	});
	expect(made.status, `spindle refused the webhook: ${JSON.stringify(made.body)}`).toBe(200);
	hookId = made.body.id;
};
const dropHook = async (ctx: Ctx) => {
	await spindlePost(ctx.actor, `${WEBHOOKS}.deleteWebhook`, {
		repoDid: ctx.repo.did,
		id: hookId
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
	.fill(placeholder("https://example.com/webhook"), () => hookUrl)
	.click(button("Add"))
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
	.sees(text("No webhooks yet"));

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
const deleteSecret = button("Delete");
const addSecretLink = link("Add secret");
const secretRow = target("the secret's name", (tab) => tab.getByText(secretKey, { exact: true }));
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
	.fill(placeholder("SECRET_NAME"), () => secretKey)
	.fill(placeholder("very important secret"), "hunter2")
	.click(button("Add"))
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
	.sees(text("No secrets yet"));

const spindleHost = new URL(config.spindleUrl).host;

const saveSpindle = (ctx: Ctx) => saveFor(ctx.actor, { knots: [], spindles: [spindleHost] });

const spindlePicker = target("the spindle picker", (tab) =>
	tab.getByRole("button", { name: "Spindle", exact: true })
);
const spindleOption = (name: string) =>
	target(`the spindle ${name}`, (tab) => tab.getByRole("menuitem", { name }));

const manifestSpindle = async (ctx: Ctx) => (await manifestOf(ctx)).spindle as string | undefined;

flow("choosing a spindle in the pipeline settings keeps it after a reload")
	.actor("owner")
	.repo()
	.step("save a spindle for the account", saveSpindle)

	.open(pipelines)
	.sees(spindlePicker, "No spindle")
	.click(spindlePicker)
	.click(spindleOption(spindleHost))
	.click(saveButton)
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the manifest names the spindle", async (ctx) => {
		expect(await manifestSpindle(ctx)).toContain(spindleHost);
	})
	.reload()
	.sees(text(spindleHost));

flow("removing a repo's spindle in the pipeline settings keeps it removed after a reload")
	.actor("owner")
	.repo({ spindle: config.spindleDid })

	.open(pipelines)
	.click(spindlePicker)
	.click(spindleOption("No spindle"))
	.click(saveButton)
	.click(dialogButton("Remove spindle"))
	.step("the save finishes, which leaves nothing to save", saveFinishes)
	.step("the manifest names no spindle", async (ctx) => {
		expect(await manifestSpindle(ctx)).toBeUndefined();
	})
	.reload()
	.sees(spindlePicker, "No spindle");
