import { knotReply, pulls } from "../harness/api";
import {
	bobbin,
	button,
	type Ctx,
	field,
	flow,
	hydrant,
	knot,
	link,
	mergeButton,
	not,
	page,
	patchId,
	pullId,
	refusal,
	rkeyOf,
	target,
	text,
	through,
	unique,
	where
} from "../harness/flow";
import {
	base,
	branches,
	merges,
	onBranches,
	pipelineFor,
	sendsPatch,
	subscribesToPull,
	targetIsAt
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

onBranches("the merged branch can be deleted after a merge")
	.pull(pullId, patchId, branches)
	.open(page.pull(pullId))
	.click(mergeButton)
	.sees(text("Merged"))
	.sees(button("Delete branch"));

onBranches("merging a pull request", { ci: true })
	.pull(pullId, patchId, branches)
	.open(page.pull(pullId))
	.use(merges)
	.knotStored(pullId, "completed")
	.step("the target branch moved to the feature's commit", targetIsAt(branches.from))
	.checkpoint("the merge moved the target branch")
	.step(
		"spindle has a pipeline for the push the merge made",
		pipelineFor("push", (ctx) => ctx.repo.heads[branches.from])
	);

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
		{ base: marked(ctx, "fork point"), head: ctx.repo.heads[branches.from] }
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
const composeFromFork = where(
	"the new pull form in fork mode",
	(ctx) =>
		`${ctx.upstream.path}/pulls/new?source=fork&fork=${ctx.repo.did}&sourceBranch=${branches.from}&targetBranch=${branches.into}`
);
const upstreamPulls = where("the upstream's pulls list", (ctx) => `${ctx.upstream.path}/pulls`);
const upstreamPull = where(
	"the pull on the upstream",
	(ctx) => `${ctx.upstream.path}/pulls/${rkeyOf(ctx, pullId)}`
);

flow("opening a pull request from a fork to the upstream")
	.actor("owner")
	.repo()
	.push(base)
	.actor("forker")
	.fork()
	.push({ "e2e/fork.txt": "from the fork\n" }, { branch: branches.from, base: branches.into })
	.step("the mirror has the upstream's main", async (ctx) => {
		await bobbin.hasBranch(ctx.upstream.did, branches.into, ctx.upstream.heads[branches.into]);
	})
	.mirrored()

	.open(composeFromFork)
	.fill(field("Title"), forkTitle)
	.click(button("Create pull request"))
	.sends(
		pullId,
		knot,
		(ctx) => ({
			repo: ctx.upstream.did,
			record: { state: "open", title: { text: forkTitle }, targetBranch: branches.into }
		}),
		"create"
	)
	.trace(pullId, through(knot, hydrant, bobbin))
	.use(sendsPatch({ fork: true }))
	.use(subscribesToPull)
	.at(upstreamPulls)
	.sees(link(forkTitle))

	.actor("owner")
	.open(upstreamPull)
	.sees(text(forkTitle))
	.sees(target("the fork's file in the diff", (tab) => tab.getByText("/fork.txt").first()));

const mergeDisabled = target("the disabled merge button", (tab) =>
	tab.getByRole("button", { name: "Rebase & merge", exact: true, disabled: true })
);
const conflictsSummary = target("the conflicts summary", (tab) =>
	tab.getByText("Conflicts", { exact: true })
);
const conflictedFile = target("the conflicted file", (tab) => tab.getByTitle("e2e/conflict.txt"));

const rejectMerge = (ctx: Ctx) =>
	knotReply(ctx.actor, ctx.repo.did, "sh.tangled.repo.pull.merge", {
		rkey: rkeyOf(ctx, patchId)
	});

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

const commitRow = (nth: "first" | "last") =>
	target(`the ${nth} commit's button`, (tab) =>
		tab.getByRole("button", { name: /^Show changes in / })[nth]()
	);
// the diff writes the count twice, the phone layout's copy is hidden
const changedFiles = (count: string) =>
	target(count, (tab) => tab.getByText(count).filter({ visible: true }));
const inDiff = (file: string) => target(`${file} in the diff`, (tab) => tab.getByText(`/${file}`));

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
	.sees(changedFiles("2 changed files"))
	.click(commitRow("first"))
	.at(
		where("the newest commit's range", (ctx) =>
			pullAt(
				ctx,
				`/0/${short(marked(ctx, "first"))}..${short(ctx.repo.heads[branches.from])}`
			)
		)
	)
	.sees(changedFiles("1 changed file"))
	.sees(inDiff("second.txt"))
	.sees(not(inDiff("first.txt")))
	.reload()
	.sees(changedFiles("1 changed file"))
	.sees(inDiff("second.txt"))
	.sees(not(inDiff("first.txt")))
	.click(button("Show all changes"))
	.at(where("the whole version", (ctx) => pullAt(ctx, "/0")))
	.sees(changedFiles("2 changed files"));

twoCommits("the oldest commit's button narrows the diff to the first file")
	.open(page.pull(pullId))
	.click(commitRow("last"))
	.sees(changedFiles("1 changed file"))
	.sees(inDiff("first.txt"))
	.sees(not(inDiff("second.txt")));

twoCommits("a range that names no commit in the url goes back to the whole version")
	.open(
		where("a range naming no commit", (ctx) =>
			pullAt(ctx, `/0/${"0".repeat(8)}..${"1".repeat(8)}`)
		)
	)
	.sees(changedFiles("2 changed files"))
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
		.click(mergeButton);

const closedInAnotherWindow = (name: string) =>
	onBranches(name)
		.pull(pullId, patchId, branches)
		.open(page.pull(pullId))
		.sees(mergeButton)
		.window("second")
		.open(page.pull(pullId))
		.changeState(pullId, "closed", button("Close"), button("Reopen"))
		.window()
		.click(mergeButton);

const alreadyMerged = refusal("is already merged");
const closedPull = refusal("a closed pull isn't merged");

mergedInAnotherWindow("a second merge from a stale window is refused and the page says why")
	.sees(alreadyMerged)
	.knotStored(pullId, "completed")
	.step("the target branch moved once, to the feature's commit", targetIsAt(branches.from));

mergedInAnotherWindow("a stale window stops offering merge once the knot said it was merged")
	.sees(alreadyMerged)
	.sees(not(mergeButton))
	.sees(text("Merged"));

closedInAnotherWindow(
	"merging a pull that was closed in another window is refused and the page says why"
)
	.sees(closedPull)
	.knotStored(pullId, "closed")
	.step("the target branch didn't move", targetIsAt(branches.into))
	.reload()
	.sees(button("Reopen"))
	.sees(not(mergeButton));

closedInAnotherWindow("a stale window shows the pull as closed once the knot refused the merge")
	.sees(closedPull)
	.sees(button("Reopen"))
	.sees(not(mergeButton));
