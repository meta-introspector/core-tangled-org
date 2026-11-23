import { expect } from "@playwright/test";

import { mirrorMerge, pulls } from "../harness/api";
import { config } from "../harness/config";
import { lsRemote } from "../harness/git";
import { get, ok, until, xrpc } from "../harness/net";
import {
	bobbin,
	button,
	commitRow,
	type Ctx,
	flow,
	type Flow,
	knot,
	link,
	mergeButton,
	not,
	page,
	patchId,
	pullId,
	refusedTicketId,
	rkeyOf,
	staleEdit,
	target,
	testid,
	text,
	through,
	unique,
	where,
	within
} from "../harness/flow";
import {
	authorLink,
	base,
	bobbinNamesOpener,
	branches,
	fanPulled,
	forkedAhead,
	mergedTip,
	merges,
	onBranches,
	opensForkPull,
	pipelineFor,
	reloadsUntil,
	rowOf,
	targetIsAt,
	targetTookTheFeature,
	theFan,
	theOwner,
	upstreamPull
} from "../harness/shared";

const title = unique("a pull to merge");
onBranches("a merged pull moves from the open list to the merged list")
	.pull(pullId, patchId, { ...branches, title })
	.open(page.pull(pullId))
	.use(merges)
	.open(page.pulls)
	.sees(not(link(title)))
	.open(where("the merged pulls", (ctx) => `${ctx.repo.path}/pulls?state=completed`))
	.sees(link(title));

const fanTitle = unique("a pull the owner merges");
fanPulled("a pull the owner merged still belongs to whoever opened it", fanTitle)
	.actor("owner")
	.open(page.pull(pullId))
	.use(merges)
	.step(
		"bobbin names the fan as the opener everywhere, and the owner as no one's",
		bobbinNamesOpener(pullId, "pull", theFan, theOwner)
	)
	.open(where("the merged pulls", (ctx) => `${ctx.repo.path}/pulls?state=completed`))
	.sees(within(rowOf(pullId), authorLink(theFan)));

onBranches("the merged branch can be deleted after a merge")
	.pull(pullId, patchId, branches)
	.open(page.pull(pullId))
	.use(merges)
	.sees(testid("openDeleteConfirm"));

const fanPullsFrom = (name: string, source: string, into: string, base: string) =>
	onBranches(name)
		.push({ "e2e/precious.txt": "precious\n" }, { branch: "precious", base: "main" })
		.mirrored()
		.actor("fan")
		.step(`the fan opens a pull from ${source} into ${into}`, async (ctx) => {
			const opened = await pulls.open(
				ctx.actor,
				ctx.repo.did,
				unique(`a pull from ${source}`),
				into,
				{ base: ctx.repo.heads[base], head: ctx.repo.heads[source] },
				source
			);
			ctx.adopt(pullId, opened.ticket);
			ctx.adopt(patchId, opened.patch);
			await bobbin.indexed(opened.ticket);
			await bobbin.indexed(opened.patch);
		})
		.actor("owner");

const offersNoDelete = (flow: Flow) =>
	flow
		.open(page.pull(pullId))
		.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
		.reload()
		.sees(not(button("Delete branch")));

fanPullsFrom(
	"a closed pull doesn't offer to delete a branch that moved past it",
	"precious",
	"main",
	"main"
)
	.push({ "e2e/later.txt": "later\n" }, { branch: "precious" })
	.mirrored()
	.use(offersNoDelete);

fanPullsFrom(
	"a closed pull doesn't offer to delete the default branch",
	"main",
	"feature",
	"main"
).use(offersNoDelete);

onBranches("merging a pull request", { ci: true })
	.pull(pullId, patchId, branches)
	.open(page.pull(pullId))
	.use(merges)
	.knotStored(pullId, "completed")
	.step("the target branch took the feature's commit", targetTookTheFeature())
	.checkpoint("the merge moved the target branch")
	.step("spindle has a pipeline for the push the merge made", pipelineFor("push", mergedTip));

// the patch names the merge base, so if the target moved after the feature was cut, open from the fork point
const marks = new Map<string, string>();
const mark = (name: string) => async (ctx: Ctx) => {
	marks.set(`${ctx.repo.did} ${name}`, ctx.pushed.sha);
};
const marked = (ctx: Ctx, name: string) => {
	const sha = marks.get(`${ctx.repo.did} ${name}`);
	if (!sha) throw new Error(`no commit was marked ${name} for ${ctx.repo.did}`);
	return sha;
};
const markForkPoint = mark("fork point");
const openFromForkPoint = (title?: string) => async (ctx: Ctx) => {
	const opened = await pulls.open(
		ctx.actor,
		ctx.repo.did,
		title ?? unique("a pull"),
		branches.into,
		{ base: marked(ctx, "fork point"), head: ctx.repo.heads[branches.from] },
		branches.from
	);
	ctx.adopt(pullId, opened.ticket);
	ctx.adopt(patchId, opened.patch);
	await bobbin.indexed(opened.ticket);
	await bobbin.indexed(opened.patch);
};

// the pull page checks the target's tip through bobbin, so the mirror needs it first
const mirroredTip = async (ctx: Ctx) => {
	await bobbin.hasBranch(ctx.repo.did, branches.into, ctx.repo.heads[branches.into]);
};

const pullAt = (ctx: Ctx, tail: string) => `${ctx.repo.path}/pulls/${rkeyOf(ctx, pullId)}${tail}`;

const forkTitle = unique("a fix from my fork");

forkedAhead("opening a pull request from a fork to the upstream")
	.use(opensForkPull(forkTitle))

	.actor("owner")
	.open(upstreamPull)
	.sees(text(forkTitle))
	.step("the diff shows up", reloadsUntil(testid("diffFileName", { path: "e2e/fork.txt" })))
	.sees(testid("diffFileName", { path: "e2e/fork.txt" }));

const mergeDisabled = target("the disabled merge button", (tab) =>
	tab
		.locator('[data-testid="mergeChoice"] [data-testid="primaryAction"]:disabled')
		.filter({ visible: true })
);
const conflictsSummary = testid("conflictsSummary");
const conflictedFile = testid("conflictedFile", { filename: "e2e/conflict.txt" });

const rejectMerge = (ctx: Ctx) =>
	mirrorMerge(
		ctx.actor,
		ctx.repo.did,
		branches.into,
		ctx.repo.heads[branches.into],
		ctx.repo.heads[branches.from]
	);

flow("a pull whose branches conflict can't be merged and the page says which file")
	.actor("owner")
	.repo()
	.push({ "e2e/conflict.txt": "base\n" })
	.step("mark the fork point", markForkPoint)
	.push(
		{ "e2e/conflict.txt": "the feature's line\n" },
		{ branch: branches.from, base: branches.into }
	)
	.push({ "e2e/conflict.txt": "the target's line\n" })
	.step("the mirror has the target's new tip", mirroredTip)
	.mirrored()
	.step("open the pull", openFromForkPoint())

	.open(page.pull(pullId))
	.sees(conflictsSummary)
	.sees(mergeDisabled)
	.click(conflictsSummary)
	.sees(conflictedFile)
	.rejects("merging the conflicting pull", rejectMerge, 409)
	.knotStored(pullId, "open")
	.step("the target branch didn't move", targetIsAt(branches.into));

const unionConflict = { ".gitattributes": "e2e/conflict.txt merge=union\n" };

// both branches rewrite the same line, so only a merge=union attribute keeps it clean
const sameLine = (
	name: string,
	{ base = {}, feature = {} }: { base?: Record<string, string>; feature?: Record<string, string> }
) =>
	flow(name)
		.actor("owner")
		.repo()
		.push({ ...base, "e2e/conflict.txt": "base\n" })
		.step("mark the fork point", markForkPoint)
		.push(
			{ ...feature, "e2e/conflict.txt": "the feature's line\n" },
			{ branch: branches.from, base: branches.into }
		)
		.push({ "e2e/conflict.txt": "the target's line\n" })
		.step("the mirror has the target's new tip", mirroredTip)
		.mirrored()
		.step("open the pull", openFromForkPoint());

const mergeCheck = async (ctx: Ctx) =>
	ok(
		"the merge check",
		await get(
			xrpc(config.bobbinUrl, "sh.tangled.git.temp2.mergeCheck", {
				targetRepo: ctx.repo.did,
				targetCommit: ctx.repo.heads[branches.into],
				sourceRepo: ctx.repo.did,
				sourceCommit: ctx.repo.heads[branches.from]
			})
		)
	) as { isConflicted: boolean };

const targetHasBothLines = async (ctx: Ctx) => {
	const tip = (await lsRemote(ctx.actor, ctx.repo.did))[`refs/heads/${branches.into}`];
	expect(tip, "the target branch didn't move").not.toBe(ctx.repo.heads[branches.into]);
	const merged = await until("the mirror serves the merged file", 30_000, async () => {
		const { status, body } = await get(
			xrpc(config.bobbinUrl, "org.tangled.temp.git.getBlob", {
				repo: ctx.repo.did,
				ref: tip,
				path: "e2e/conflict.txt"
			})
		);
		return [status === 200, `${status} ${JSON.stringify(body)}`, body];
	});
	expect(merged).toBe("the target's line\nthe feature's line\n");
};

for (const style of ["rebase", "merge"] as const)
	sameLine(`a ${style} takes both lines of a file the target marks merge=union`, {
		base: unionConflict
	})
		.step("the merge check finds no conflict", async (ctx) =>
			expect((await mergeCheck(ctx)).isConflicted).toBe(false)
		)
		.step(`the ${style} goes through`, async (ctx) =>
			ok(
				`the ${style}`,
				await mirrorMerge(
					ctx.actor,
					ctx.repo.did,
					branches.into,
					ctx.repo.heads[branches.into],
					ctx.repo.heads[branches.from],
					style
				)
			)
		)
		.step("the target branch has both lines", targetHasBothLines);

sameLine("a pull can't mark its own file merge=union to get past a conflict", {
	feature: unionConflict
})
	.open(page.pull(pullId))
	.sees(conflictsSummary)
	.click(conflictsSummary)
	.sees(conflictedFile)
	.rejects("merging the conflicting pull", rejectMerge, 409)
	.step("the target branch didn't move", targetIsAt(branches.into));

flow("a pull merges when the target gained another file in the same folder")
	.actor("owner")
	.repo()
	.push(base)
	.step("mark the fork point", markForkPoint)
	.push({ "e2e/feature.txt": "feature\n" }, { branch: branches.from, base: branches.into })
	.push({ "e2e/target.txt": "target\n" })
	.step("the mirror has the target's new tip", mirroredTip)
	.mirrored()
	.step("open the pull", openFromForkPoint())

	.open(page.pull(pullId))
	.sees(not(mergeDisabled))
	.use(merges)
	.knotStored(pullId, "completed");

const short = (sha: string) => sha.slice(0, 8);

const changedFiles = (count: number) => testid("changedFilesCount", { count });
const inDiff = (file: string) => testid("diffFileName", { path: `e2e/${file}` });

// two buttons match here, the graph dot and the label, so take the first
const showAllChanges = target("the all changes row", (tab, ctx) =>
	testid("selectAll").locate(tab, ctx).first()
);

const twoCommits = (name: string) =>
	flow(name)
		.actor("owner")
		.repo()
		.push(base)
		.step("mark the fork point", markForkPoint)
		.push({ "e2e/first.txt": "first\n" }, { branch: branches.from, base: branches.into })
		.step("mark the first commit", mark("first"))
		.push({ "e2e/second.txt": "second\n" }, { branch: branches.from })
		.mirrored()
		.step("open the pull", openFromForkPoint());

twoCommits("narrowing a pull's diff to one commit and back to all of them")
	.open(page.pull(pullId))
	.sees(changedFiles(2))
	.click(commitRow("first"))
	.at(
		where("the newest commit's range", (ctx) =>
			pullAt(
				ctx,
				`/0/${short(marked(ctx, "first"))}..${short(ctx.repo.heads[branches.from])}`
			)
		)
	)
	.sees(changedFiles(1))
	.sees(inDiff("second.txt"))
	.sees(not(inDiff("first.txt")))
	.reload()
	.sees(changedFiles(1))
	.sees(inDiff("second.txt"))
	.sees(not(inDiff("first.txt")))
	.click(showAllChanges)
	.at(where("the whole version", (ctx) => pullAt(ctx, "/0")))
	.sees(changedFiles(2));

twoCommits("the oldest commit's button narrows the diff to the first file")
	.open(page.pull(pullId))
	.click(commitRow("last"))
	.sees(changedFiles(1))
	.sees(inDiff("first.txt"))
	.sees(not(inDiff("second.txt")));

twoCommits("a range that names no commit in the url goes back to the whole version")
	.open(
		where("a range naming no commit", (ctx) =>
			pullAt(ctx, `/0/${"0".repeat(8)}..${"1".repeat(8)}`)
		)
	)
	.sees(changedFiles(2))
	.at(where("the version without the range", (ctx) => pullAt(ctx, "/0")));

const mergedInAnotherWindow = (name: string) =>
	onBranches(name)
		.pull(pullId, patchId, branches)
		.open(page.pull(pullId))
		.sees(mergeButton)
		.window("second")
		.open(page.pull(pullId))
		.use(merges)
		.window()
		.click(mergeButton)
		.sees(staleEdit)
		.sendsNothing(refusedTicketId);

const closedInAnotherWindow = (name: string) =>
	onBranches(name)
		.pull(pullId, patchId, branches)
		.open(page.pull(pullId))
		.sees(mergeButton)
		.window("second")
		.open(page.pull(pullId))
		.changeState(pullId, "closed", testid("requestClose"), testid("changeState"))
		.window()
		.click(mergeButton)
		.sees(staleEdit)
		.sendsNothing(refusedTicketId);

mergedInAnotherWindow("a second merge from a stale window is refused and the page says why")
	.knotStored(pullId, "completed")
	.step("the target branch moved once", targetTookTheFeature());

mergedInAnotherWindow("a stale window stops offering merge once the knot said it was merged")
	.sees(not(mergeButton))
	.reload()
	.sees(testid("ticketStatePill", { state: "completed" }));

closedInAnotherWindow(
	"merging a pull that was closed in another window is refused and the page says why"
)
	.knotStored(pullId, "closed")
	.step("the target branch didn't move", targetIsAt(branches.into))
	.reload()
	.sees(testid("changeState"))
	.sees(not(mergeButton));

closedInAnotherWindow("a stale window shows the pull as closed once the knot refused the merge")
	.sees(not(mergeButton))
	.reload()
	.sees(testid("changeState"));
