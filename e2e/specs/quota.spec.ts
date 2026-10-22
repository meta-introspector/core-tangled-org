import { expect } from "@playwright/test";

import { quotas } from "../harness/api";
import { config, seeded } from "../harness/config";
import { type Ctx, flow, text, where } from "../harness/flow";
import { until } from "../harness/net";
import { spindle } from "../harness/services";
import { workflow, workflowPath } from "../harness/shared";

const MINUTES = "ci_minutes_monthly";

const resetsAt = () => {
	const now = new Date();
	const next = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1));
	return `${next.toISOString().slice(0, 10)} 00:00 UTC`;
};
const usedUp = (who: "owner" | "repo") =>
	`monthly CI minutes used up (${who}): 1 of 1, resets ${resetsAt()}`;

const ownerDid = (ctx: Ctx) => ctx.actor.did;
const repoDid = (ctx: Ctx) => ctx.repo.did;

// the chore goes in before the set, so a crash after it still gets unset
const limitToOneMinute = (whose: (ctx: Ctx) => string) => async (ctx: Ctx) => {
	const did = whose(ctx);
	ctx.owe(`monthly ci minutes limit of ${did}`, {
		kind: "limit",
		by: seeded.alice,
		did,
		resource: MINUTES
	});
	await quotas.set(did, MINUTES, 1);
};

const minutesUsed = async (did: string) =>
	(await quotas.usage(did)).find((row) => row.resource === MINUTES)?.used ?? 0;

const usedMinutes =
	(what: string, whose: (ctx: Ctx) => string, minutes: number) => async (ctx: Ctx) => {
		await until(`spindle should bill ${what} ${minutes} minutes`, 10_000, async () => {
			const used = await minutesUsed(whose(ctx));
			return [used === minutes, `it billed ${used}`];
		});
	};

const runs = new WeakMap<Ctx, Awaited<ReturnType<typeof spindle.finishedRun>>>();

const succeeds = async (ctx: Ctx) => {
	const run = await spindle.finishedRun(ctx.repo.did, ctx.pushed.sha);
	expect(run.workflow.status, JSON.stringify(run.workflow)).toBe("success");
};

const isDenied = (who: "owner" | "repo") => async (ctx: Ctx) => {
	const run = await spindle.finishedRun(ctx.repo.did, ctx.pushed.sha);
	runs.set(ctx, run);
	expect(run.workflow.status, JSON.stringify(run.workflow)).toBe("failed");
	expect(run.workflow.error).toBe(usedUp(who));
};

const deniedWorkflow = where("the denied workflow", (ctx) => {
	const { pipeline, workflow } = runs.get(ctx)!;
	return `${ctx.repo.path}/pipelines/${pipeline}/workflow/${workflow.id}`;
});

const second = { "e2e/second.txt": "second\n" };

flow("a workflow is denied once the owner's monthly ci minutes are used up")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("limit the owner to one ci minute a month", limitToOneMinute(ownerDid))
	.push({ [workflowPath]: workflow })
	.step("spindle runs the first workflow to success", succeeds)
	.step("spindle billed the owner one of one minutes", usedMinutes("the owner", ownerDid, 1))
	.step("spindle billed the repo one minute too", usedMinutes("the repo", repoDid, 1))
	.push(second)
	.step("spindle fails the second workflow, saying the minutes are used up", isDenied("owner"))
	.step("the denied workflow was not billed", usedMinutes("the owner", ownerDid, 1))
	.open(deniedWorkflow)
	.sees(text(usedUp("owner")));

flow("a workflow is denied once the repo's monthly ci minutes are used up")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.step("limit the repo to one ci minute a month", limitToOneMinute(repoDid))
	.push({ [workflowPath]: workflow })
	.step("spindle runs the first workflow to success", succeeds)
	.step("spindle billed the repo one of one minutes", usedMinutes("the repo", repoDid, 1))
	.step("spindle billed the unlimited owner too", usedMinutes("the owner", ownerDid, 1))
	.push(second)
	.step("spindle fails the second workflow, saying the minutes are used up", isDenied("repo"))
	.open(deniedWorkflow)
	.sees(text(usedUp("repo")));
