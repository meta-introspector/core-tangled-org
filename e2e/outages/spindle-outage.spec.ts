import { test } from "@playwright/test";

import { knotReply, serviceDo } from "../harness/api";
import { config, type Account } from "../harness/config";
import { collaboratorId, flow, type Ctx, type Flow } from "../harness/flow";
import { sleep, until } from "../harness/net";
import { isReady, rewindJetstreamCursor, startProcess, stopProcess } from "../harness/processes";
import { spindle } from "../harness/services";
import { recall, remember, workflow, workflowPath } from "../harness/shared";

const SPINDLE = "spindle";
const ADD = "com.atproto.repo.createRecord";
const REMOVE = "com.atproto.repo.deleteRecord";

// a flow can die with spindle still stopped, and the next one needs it up
test.afterEach(async () => {
	if (!(await isReady(SPINDLE))) await startProcess(SPINDLE);
});

// spindle checks its own stored collaborators here, not the knot's
const listWebhooks = (who: Account, ctx: Ctx) =>
	serviceDo(who, config.spindleUrl, config.spindleDid, "org.tangled.temp.webhook.listWebhooks", {
		params: { repoDid: ctx.repo.did }
	});

const spindleAllows = (label: string, allowed: boolean) => async (ctx: Ctx) => {
	const who = recall(ctx, label);
	await until(
		`spindle should ${allowed ? "allow" : "refuse"} ${label} on ${ctx.repo.did}`,
		60_000,
		async () => {
			const { status, body } = await listWebhooks(who, ctx);
			return [(status === 200) === allowed, `it answered ${status} ${JSON.stringify(body)}`];
		}
	);
};

const collaboration = (nsid: string, label: string) => async (ctx: Ctx) => {
	const reply = await knotReply(ctx.actor, ctx.repo.did, nsid, {
		collection: collaboratorId.nsid,
		rkey: recall(ctx, label).did,
		...(nsid === ADD
			? { record: { $type: collaboratorId.nsid, createdAt: new Date().toISOString() } }
			: {})
	});
	if (reply.status !== 200)
		throw new Error(`${nsid} for ${label} answered ${JSON.stringify(reply.body)}`);
};

// cursor 1 is older than anything jetstream keeps
const longOutage = async () => rewindJetstreamCursor(1);

const servedRepo = (name: string) =>
	flow(name)
		.actor("owner")
		.repo({ spindle: config.spindleDid })
		.push({ [workflowPath]: workflow })
		.step("spindle has a pipeline for the first push", (ctx) =>
			spindle.hasPipeline(ctx.repo.did, ctx.pushed.sha, "push")
		);

const withTwoHelpers = (flow: Flow) =>
	flow
		.actor("keeper")
		.step("remember the keeper", remember("keeper"))
		.actor("leaver")
		.step("remember the leaver", remember("leaver"))
		.actor("owner")
		.step("the owner adds the leaver", collaboration(ADD, "leaver"))
		.step("spindle lets the leaver in", spindleAllows("leaver", true))
		.step("spindle keeps the keeper out", spindleAllows("keeper", false));

const whileSpindleIsDown = (flow: Flow) =>
	flow
		.step("spindle stops", () => stopProcess(SPINDLE))
		.step("the owner adds the keeper", collaboration(ADD, "keeper"))
		.step("the owner removes the leaver", collaboration(REMOVE, "leaver"))
		.step("spindle's saved cursor is older than jetstream's history", longOutage);

const caughtUp = (flow: Flow) =>
	flow
		.step("spindle lets the keeper in", spindleAllows("keeper", true))
		.step("spindle turns the leaver away", spindleAllows("leaver", false))
		.step("spindle still serves the owner", async (ctx) => {
			const { status, body } = await listWebhooks(ctx.actor, ctx);
			if (status !== 200)
				throw new Error(`spindle answered ${status} ${JSON.stringify(body)}`);
		})
		.push({ "e2e/after.txt": "after the outage\n" })
		.step("spindle has a pipeline for a push after the outage", (ctx) =>
			spindle.hasPipeline(ctx.repo.did, ctx.pushed.sha, "push", 60_000)
		);

servedRepo("a spindle down for longer than jetstream remembers catches up on collaborators")
	.use(withTwoHelpers)
	.use(whileSpindleIsDown)
	.step("spindle starts", () => startProcess(SPINDLE))
	.use(caughtUp);

// a boot that never finishes catching up still has to leave the gap for the next one
servedRepo("a spindle stopped again while it catches up still catches up on the next start")
	.use(withTwoHelpers)
	.use(whileSpindleIsDown)
	.step("spindle starts", () => startProcess(SPINDLE, "started"))
	.step("spindle stops again at once", () => stopProcess(SPINDLE))
	.step("spindle starts and stops once more", async () => {
		await startProcess(SPINDLE, "started");
		await sleep(1_000);
		await stopProcess(SPINDLE);
	})
	.step("spindle starts for good", () => startProcess(SPINDLE))
	.use(caughtUp);

servedRepo("a push while spindle is down gets its pipeline once spindle is back")
	.step("spindle stops", () => stopProcess(SPINDLE))
	.push({ "e2e/while-down.txt": "pushed while spindle was down\n" })
	.step("spindle starts", () => startProcess(SPINDLE))
	.step("spindle has a pipeline for the push it missed", (ctx) =>
		spindle.hasPipeline(ctx.repo.did, ctx.pushed.sha, "push", 120_000)
	);
