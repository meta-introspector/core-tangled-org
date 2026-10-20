import { expect } from "@playwright/test";

import { config } from "../harness/config";
import {
	type Ctx,
	bobbin,
	flow,
	hydrant,
	knot,
	page,
	patchId,
	pullId,
	rkeyOf,
	testid,
	through
} from "../harness/flow";
import { get, sleep, until, xrpc } from "../harness/net";
import {
	base,
	branches,
	deletesBranch,
	merges,
	onBranches,
	pipelineFor,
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

interface Pipeline {
	commit: string;
	trigger?: { $type?: string };
	workflows?: { id: string }[];
}

const pullPipelines = async (ctx: Ctx, sha: string) => {
	const { status, body } = await get(
		xrpc(config.spindleUrl, "org.tangled.ci.queryPipelines", {
			repo: ctx.repo.did,
			commits: sha
		})
	);
	expect(status, `spindle answered ${JSON.stringify(body)}`).toBe(200);
	return ((body.pipelines ?? []) as Pipeline[]).filter(
		(p) => p.commit === sha && p.trigger?.$type?.endsWith(".event.pullRequest")
	);
};

const runs = (id: string, sha: (ctx: Ctx) => string) => (ctx: Ctx) =>
	until(`spindle should run ${id} for the pull at ${sha(ctx)}`, 30_000, async () => {
		const found = await pullPipelines(ctx, sha(ctx));
		const ran = found.some((p) => p.workflows?.some((w) => w.id === id));
		return [ran, `it listed ${found.length} pull request pipelines for the head`];
	});

// spindle reads the stream within a second or two, so this long without a pipeline means none
const runsNothing = (sha: (ctx: Ctx) => string) => async (ctx: Ctx) => {
	await sleep(15_000);
	expect(await pullPipelines(ctx, sha(ctx)), "pull request pipelines for the head").toEqual([]);
};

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

onBranches("a pull from someone who isn't a collaborator runs nothing", { ci: true })
	.actor("author")
	.pull(pullId, patchId, branches)
	.step("no pipeline for the opened pull", runsNothing(head))
	.open(page.pull(pullId))
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
	.changeState(pullId, "open", testid("changeState"), testid("requestClose"))
	.step("no pipeline after the close and the reopen", runsNothing(head))
	.actor("owner")
	.push({ "e2e/more.txt": "more\n" }, { branch: branches.from })
	.mirrored()
	.actor("author")
	.open(page.pull(pullId))
	.click(testid("resubmit"))
	.sends(patchId, knot, (ctx) => ({ record: { ticket: rkeyOf(ctx, pullId) } }), "create")
	.trace(patchId, through(knot, hydrant, bobbin))
	.step("no pipeline for the resubmitted head", runsNothing(head));
