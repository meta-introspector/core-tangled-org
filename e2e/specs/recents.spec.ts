import { expect } from "@playwright/test";

import {
	type Ctx,
	type Flow,
	flow,
	page,
	patchId,
	pullId,
	rkeyOf,
	testid,
	text,
	ticketId,
	unique,
	where,
	within
} from "../harness/flow";
import { until } from "../harness/net";
import { recentsIn } from "../harness/services";
import { branches, onBranches } from "../harness/shared";

const home = where("the home page", () => "/");
const row = (kind: "repo" | "issue" | "pull") => testid("recentItem", { kind });

flow("a new account has no recent pages on the home page")
	.actor("owner")
	.open(home)
	.sees(text("No recent pages yet."));

const issueTitle = unique("an issue to come back to");
const pullTitle = unique("a pull to come back to");

const rowPaths = (ctx: Ctx) =>
	testid("recentItem")
		.locate(ctx.page, ctx)
		.evaluateAll((links) => links.map((link) => link.getAttribute("href")));

const visitedPaths = (ctx: Ctx) => [
	`${ctx.repo.path}/pulls/${rkeyOf(ctx, pullId)}`,
	`${ctx.repo.path}/issues/${rkeyOf(ctx, ticketId)}`,
	ctx.repo.path
];

const visitsRepoIssueAndPull = (chain: Flow) =>
	chain
		.pull(pullId, patchId, { ...branches, title: pullTitle })
		.ticket(ticketId, { title: issueTitle })
		.open(page.repo)
		.open(page.issue(ticketId))
		.sees(within(testid("ticketTitle"), text(issueTitle)))
		.open(page.pull(pullId))
		.sees(within(testid("ticketTitle"), text(pullTitle)));

const listsThemNewestFirst = (chain: Flow) =>
	chain
		.open(home)
		.step("the pull, the issue and the repo are listed in that order", async (ctx) => {
			await expect.poll(() => rowPaths(ctx)).toEqual(visitedPaths(ctx));
		})
		.sees(within(row("pull"), text(pullTitle)))
		.sees(within(row("issue"), text(issueTitle)));

onBranches("the home page lists the repo, issue and pull just opened, newest first")
	.use(visitsRepoIssueAndPull)
	.use(listsThemNewestFirst)
	.click(row("issue"))
	.at(page.issue(ticketId));

onBranches("recent pages follow the account to another browser")
	.use(visitsRepoIssueAndPull)
	.step("pocket keeps the three pages", (ctx) =>
		until(`pocket should keep the recents of ${ctx.actor.handle}`, 30_000, async () => {
			const items = await recentsIn(ctx.actor);
			return [items.length === 3, `it keeps ${JSON.stringify(items)}`];
		})
	)
	.device("laptop")
	.use(listsThemNewestFirst);
