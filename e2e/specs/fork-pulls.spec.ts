import { expect } from "@playwright/test";

import { spindlePost } from "../harness/api";
import {
	commitRow,
	type Ctx,
	link,
	not,
	pullId,
	target,
	testid,
	unique,
	where
} from "../harness/flow";
import { lsRemote } from "../harness/git";
import { spindle } from "../harness/services";
import {
	branches,
	forkedAhead,
	merges,
	opensForkPull,
	resubmitsForkPatch,
	runsNothing,
	upstreamPull
} from "../harness/shared";
import { delivers, dropsHook, hookOn, nothingMore } from "../harness/webhooks";

const forkTitle = unique("a fix from my fork");
const forkHead = (ctx: Ctx) => ctx.repo.heads[branches.from];
const upstreamDid = (ctx: Ctx) => ctx.upstream.did;
const completed = testid("ticketStatePill", { state: "completed" });

const upstreamMerged = where(
	"the upstream's merged pulls",
	(ctx) => `${ctx.upstream.path}/pulls?state=completed`
);

forkedAhead("merging a fork pull request moves the upstream's target to the fork's commit")
	.use(opensForkPull(forkTitle))

	.actor("owner")
	.open(upstreamPull)
	.use(merges)
	.knotStored(pullId, "completed")
	.step("the upstream's target branch moved to the fork's commit", async (ctx) => {
		const heads = await lsRemote(ctx.actor, ctx.upstream.did);
		expect(heads[`refs/heads/${branches.into}`]).toBe(forkHead(ctx));
	})
	.checkpoint("the merge moved the upstream's target branch")
	.reload()
	.sees(completed)
	.open(upstreamMerged)
	.sees(link(forkTitle));

const pushedFile = testid("diffFileName", { path: "e2e/more.txt" });
// no round labels here, so the commit rows tell the rounds apart
forkedAhead("resubmitting a fork pull request after pushing to the fork's branch")
	.use(opensForkPull(forkTitle))
	.push({ "e2e/more.txt": "more\n" }, { branch: branches.from })
	.mirrored()
	.open(upstreamPull)
	.sees(not(pushedFile))
	.sees(testid("resubmit"))
	.use(resubmitsForkPatch)
	.reload()
	.sees(pushedFile)
	.sees(commitRow(2))
	.sees(not(commitRow(3)));

// spindle has no button for this yet, so it goes through the api
const runsByHand = async (ctx: Ctx) => {
	const reply = await spindlePost(ctx.actor, "sh.tangled.ci.triggerPipeline", {
		repo: ctx.upstream.did,
		trigger: {
			$type: "sh.tangled.ci.trigger#pullRequest",
			action: "opened",
			sourceRepo: ctx.repo.did,
			sourceBranch: branches.from,
			targetBranch: branches.into,
			sourceSha: forkHead(ctx),
			pull: ctx.get(pullId).uri
		}
	});
	expect(reply.status, `spindle answered ${JSON.stringify(reply.body)}`).toBe(200);
};

forkedAhead("a fork pull request from someone who isn't a collaborator runs no pipeline", {
	ci: true
})
	.use(opensForkPull(forkTitle))
	.step("no pipeline for the opened pull", runsNothing(forkHead, upstreamDid))
	.push({ "e2e/more.txt": "more\n" }, { branch: branches.from })
	.mirrored()
	.open(upstreamPull)
	.use(resubmitsForkPatch)
	.reload()
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
	.changeState(pullId, "open", testid("changeState"), testid("requestClose"))
	.step(
		"no pipeline after the resubmit, the close and the reopen",
		runsNothing(forkHead, upstreamDid)
	)

	.actor("owner")
	.step("the owner runs the pull's pipeline by hand", runsByHand)
	.step("spindle has a pull request pipeline at the fork's head", (ctx) =>
		spindle.hasPipeline(ctx.upstream.did, forkHead(ctx), "pullRequest")
	);

// the hook belongs to the upstream, but the flow's repo is the fork
const onUpstream = (step: (ctx: Ctx) => Promise<unknown>) => async (ctx: Ctx) => {
	const fork = ctx.repo;
	ctx.repo = ctx.upstream;
	try {
		await step(ctx);
	} finally {
		ctx.repo = fork;
	}
};

const forks = new WeakMap<Ctx, { did: string; sha: string; forker: string }>();
const rememberFork = async (ctx: Ctx) => {
	forks.set(ctx, { did: ctx.repo.did, sha: forkHead(ctx), forker: ctx.actor.did });
};

const pullEvents = ["pull_request:created", "pull_request:merged"];

const forkPullDelivered = (action: string, state: string) =>
	onUpstream(
		delivers(`pull_request:${action}`, "Tangled-Hook/pull_request", (body, ctx) => {
			const fork = forks.get(ctx);
			if (!fork) throw new Error("this step needs the fork remembered first");
			expect(body).toMatchObject({
				action,
				sender: { did: ctx.actor.did },
				pull_request: {
					title: forkTitle,
					state,
					target_branch: branches.into,
					round_number: 1,
					owner: { did: fork.forker },
					source: { repo: fork.did, branch: branches.from, sha: fork.sha }
				}
			});
		})
	);

forkedAhead("fork pull request webhooks name the fork as the source", { ci: true })
	.step("remember the fork", rememberFork)
	.actor("owner")
	.step("spindle has a pipeline for the first push", (ctx) =>
		spindle.hasPipeline(ctx.upstream.did, ctx.upstream.heads[branches.into], "push")
	)
	.step(
		"point a webhook at the upstream",
		onUpstream(hookOn(pullEvents, { secret: "e2e-webhook-secret" }))
	)
	.actor("forker")
	.use(opensForkPull(forkTitle))
	.step("the receiver got the new pull", forkPullDelivered("created", "open"))

	.actor("owner")
	.open(upstreamPull)
	.use(merges)
	.step("the receiver got the merge", forkPullDelivered("merged", "merged"))
	.step("nothing else arrived", onUpstream(nothingMore))
	.step("take the webhook away", onUpstream(dropsHook));
