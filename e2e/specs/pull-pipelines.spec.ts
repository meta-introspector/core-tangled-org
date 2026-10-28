import { expect } from "@playwright/test";

import { config } from "../harness/config";
import {
	type Ctx,
	bobbin,
	flow,
	hydrant,
	knot,
	link,
	page,
	patchId,
	pullId,
	rkeyOf,
	testid,
	through,
	where
} from "../harness/flow";
import { until } from "../harness/net";
import {
	base,
	branches,
	deletesBranch,
	merges,
	onBranches,
	pipelineFor,
	pullPipelines,
	waitsForApproval,
	workflow,
	workflowPath
} from "../harness/shared";

// only a close or a merge runs this one, the default types leave both out
const doneWorkflow = `engine: dummy
when:
  - event: pull_request
    branch: ["main"]
    types: [closed, merged]
steps:
  - name: bye
    command: echo "done"
`;
const donePath = ".tangled/workflows/done.yml";

const head = (ctx: Ctx) => ctx.repo.heads[branches.from];

const runs = (id: string, sha: (ctx: Ctx) => string) => (ctx: Ctx) =>
	until(`spindle should run ${id} for the pull at ${sha(ctx)}`, 30_000, async () => {
		const found = await pullPipelines(ctx.repo.did, sha(ctx));
		const ran = found.some((p) => p.workflows?.some((w) => w.id === id));
		return [ran, `it listed ${found.length} pull request pipelines for the head`];
	});

const withDone = (name: string) =>
	flow(name)
		.actor("owner")
		.repo({ spindle: config.spindleDid })
		.push({ ...base, [workflowPath]: workflow, [donePath]: doneWorkflow })
		.push({ "e2e/feature.txt": "feature\n" }, { branch: branches.from, base: branches.into })
		.mirrored()
		.pull(pullId, patchId, branches)
		.step("spindle runs the default workflow for the opened pull", runs("ci.yml", head));

onBranches("opening a pull request runs a pull_request pipeline for its head", { ci: true })
	.pull(pullId, patchId, branches)
	.step("spindle has a pull request pipeline for the head", pipelineFor("pullRequest", head));

const pullRuns = new WeakMap<Ctx, { id: string; workflow: string }>();
const pullRun = where("the pull request run", (ctx) => {
	const run = pullRuns.get(ctx)!;
	return `${ctx.repo.path}/pipelines/${run.id}/workflow/${run.workflow}`;
});

onBranches("a pull request run links back to its pull", { ci: true })
	.pull(pullId, patchId, branches)
	.step("spindle runs the default workflow for the opened pull", runs("ci.yml", head))
	.step("remember the run", async (ctx) => {
		const [run] = await pullPipelines(ctx.repo.did, head(ctx));
		pullRuns.set(ctx, { id: run.id, workflow: run.workflows![0].id });
	})
	.open(pullRun)
	.sees(link("Open PR"))
	.click(link("Open PR"))
	.step("the link lands on the pull", (ctx) =>
		expect
			.poll(() => new URL(ctx.page.url()).pathname)
			.toMatch(new RegExp(`^${ctx.repo.path}/pulls/${rkeyOf(ctx, pullId)}(/|$)`))
	);

withDone("closing a pull request runs its types: [closed] workflow")
	.open(page.pull(pullId))
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
	.step("spindle runs the close workflow at the head", runs("done.yml", head));

withDone("a merged pull request runs its types: [merged] workflow")
	.open(page.pull(pullId))
	.use(merges)
	.step("spindle runs the merge workflow at the head", runs("done.yml", head));

// the head is then only kept by the knot's keep ref
withDone("closing a pull request whose branch is gone still runs at the old head")
	.step("delete the source branch", deletesBranch(branches.from))
	.open(page.pull(pullId))
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
	.step("spindle runs the close workflow at the old head", runs("done.yml", head));

onBranches("a pull from someone who isn't a collaborator waits for approval", { ci: true })
	.actor("author")
	.pull(pullId, patchId, branches)
	.step("the opened pull's pipeline is blocked", waitsForApproval(head))
	.open(page.pull(pullId))
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
	.changeState(pullId, "open", testid("changeState"), testid("requestClose"))
	.step("still blocked after the close and the reopen", waitsForApproval(head))
	.actor("owner")
	.push({ "e2e/more.txt": "more\n" }, { branch: branches.from })
	.mirrored()
	.actor("author")
	.open(page.pull(pullId))
	.click(testid("resubmit"))
	.sends(patchId, knot, (ctx) => ({ patch: { ticket: rkeyOf(ctx, pullId) } }), "create")
	.trace(patchId, through(knot, hydrant, bobbin))
	.step("the resubmitted head is blocked too", waitsForApproval(head));
