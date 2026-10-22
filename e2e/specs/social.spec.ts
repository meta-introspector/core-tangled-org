import { expect } from "@playwright/test";

import { pdsCall } from "../harness/api";
import { type Account, config } from "../harness/config";
import {
	bobbin,
	commentId,
	type Ctx,
	flow,
	followId,
	hydrant,
	knot,
	not,
	page,
	pds,
	rkeyOf,
	starCount,
	starId,
	subscriptionId,
	target,
	testid,
	text,
	through,
	ticketId,
	where,
	within
} from "../harness/flow";
import { get, until, xrpc } from "../harness/net";
import { type Notice, noticesOf } from "../harness/services";
import { deletesIssue, pdsRecordUrl, recall, remember } from "../harness/shared";
import { type Follow } from "../harness/lexicons";

const noticeFor = async (ctx: Ctx, type: string, about: (notice: Notice) => boolean) =>
	until(`deliberi should list a ${type} notice for ${ctx.actor.handle}`, 20_000, async () => {
		const found = (await noticesOf(ctx.actor)).filter(
			(notice) => notice.type === type && about(notice)
		);
		return [
			found.length > 0,
			`it lists ${JSON.stringify((await noticesOf(ctx.actor)).map((notice) => notice.type))}`,
			found[0]
		];
	});

const notices = where("the notifications page", () => "/notifications");
const bell = (unread: number) =>
	unread > 0 ? testid("unreadCount", { count: unread }) : not(testid("unreadCount"));
// the actor gets one notice per type, so the type alone finds the row
const noticeLink = (type: string) =>
	within(testid("notificationRow", { type }), testid("notificationPhraseLink"));

const starsOwner = (ctx: Ctx) => ({
	record: { subject: { $type: "org.tangled.feed.star#repo", identity: ctx.repo.did } }
});

flow("a star notifies the repo owner and opening the notice marks it read")
	.actor("fan")
	.step("remember the fan", remember("fan"))
	.actor("owner")
	.repo()
	.actor("fan")
	.open(page.repo)
	.click(testid("star", { starred: "false" }))
	.sends(starId, pds, starsOwner, "create")
	.trace(starId, through(pds, hydrant, bobbin))

	.actor("owner")
	.step("deliberi lists the star as unread", async (ctx) => {
		const notice = await noticeFor(
			ctx,
			"repo_starred",
			(n) => n.actorDid === recall(ctx, "fan").did
		);
		expect(notice.read).toBe(false);
	})
	.open(notices)
	.sees(noticeLink("repo_starred"))
	.sees(bell(1))
	.click(noticeLink("repo_starred"))
	.at(page.repo)
	.step("deliberi lists the star as read", async (ctx) => {
		await until("deliberi should list the star as read", 10_000, async () => {
			const found = (await noticesOf(ctx.actor)).find((n) => n.type === "repo_starred");
			return [found?.read === true, `it lists ${JSON.stringify(found)}`];
		});
	})
	.sees(bell(0))
	.open(notices)
	.sees(noticeLink("repo_starred"))
	.sees(bell(0));

const issueTitle = "somebody will answer";

// deliberi only tells subscribers, so the owner has to open the issue in the browser first
const commentedByAFan = (name: string) =>
	flow(name)
		.actor("fan")
		.step("remember the fan", remember("fan"))
		.actor("owner")
		.repo()
		.open(page.newIssue)
		.fill(testid("title"), issueTitle)
		.click(testid("submit"))
		.trace(ticketId, through(knot, hydrant, bobbin))
		.trace(subscriptionId, through(pds, hydrant, bobbin))
		.actor("fan")
		.open(page.issue(ticketId))
		.fill(testid("body"), "me too")
		.click(testid("submit"))
		.trace(commentId, through(knot, hydrant, bobbin))
		.trace(subscriptionId, through(pds))
		.actor("owner")
		.step("deliberi lists the comment as unread", async (ctx) => {
			const notice = await noticeFor(
				ctx,
				"issue_commented",
				(n) => n.actorDid === recall(ctx, "fan").did
			);
			expect(notice.issueAt).toBe(ctx.get(ticketId).uri);
		});

commentedByAFan("the notice for a comment on an issue opens that issue")
	.open(notices)
	.click(noticeLink("issue_commented"))
	.at(page.issue(ticketId))
	.sees(within(testid("ticketTitle"), text(issueTitle)));

commentedByAFan("deleting an issue takes the notice about it away")
	.open(page.issue(ticketId))
	.use(deletesIssue)
	.step("deliberi no longer lists the comment", async (ctx) => {
		await until("deliberi should drop the notice about the erased issue", 15_000, async () => {
			const left = (await noticesOf(ctx.actor)).filter(
				(n) => n.issueAt === ctx.get(ticketId).uri
			);
			return [left.length === 0, `it still lists ${JSON.stringify(left)}`];
		});
	})
	.open(notices)
	.sees(not(noticeLink("issue_commented")));

const stargazers = where("the stargazers page", (ctx) => `${ctx.repo.path}/stars`);
const handleLink = (who: (ctx: Ctx) => Account) =>
	target("the stargazer's link", (tab, ctx) =>
		tab.getByRole("link", { name: who(ctx).handle, exact: true })
	);

flow("a star shows on the repo's stargazers page")
	.actor("owner")
	.repo()
	.actor("fan")

	.open(stargazers)
	.sees(testid("emptyState"))
	.open(page.repo)
	.click(testid("star", { starred: "false" }))
	.sends(starId, pds, starsOwner, "create")
	.trace(starId, through(pds, hydrant, bobbin))
	.open(stargazers)
	.sees(handleLink((ctx) => ctx.actor))
	.sees(not(testid("emptyState")))
	.reload()
	.sees(handleLink((ctx) => ctx.actor));

const repoPaths = new WeakMap<Ctx, Record<string, string>>();
const rememberRepo = (label: string) => async (ctx: Ctx) => {
	repoPaths.set(ctx, { ...repoPaths.get(ctx), [label]: ctx.repo.path });
};
const repoRow = (label: string) =>
	target(`the ${label}'s repo in the feed`, (tab, ctx) =>
		tab.locator(`a[href="${repoPaths.get(ctx)![label]}"]`).first()
	);

const followingFeed = where("the following timeline", () => "/timeline?following=true");

flow("the following timeline shows a followed account's repo and not a stranger's")
	.actor("maker")
	.step("remember the maker", remember("maker"))
	.repo()
	.step("remember the maker's repo", rememberRepo("maker"))
	.actor("rando")
	.repo()
	.step("remember the rando's repo", rememberRepo("rando"))
	.actor("fan")
	.step("the fan follows the maker", async (ctx) => {
		const written = await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
			collection: followId.nsid,
			rkey: recall(ctx, "maker").did,
			record: { $type: followId.nsid, createdAt: new Date().toISOString() } satisfies Follow
		});
		await bobbin.indexed(written);
	})

	.open(followingFeed)
	.sees(repoRow("maker"))
	.sees(not(repoRow("rando")))
	.reload()
	.sees(repoRow("maker"))
	.sees(not(repoRow("rando")));

// one flow at a time per worker, so a module-level let is safe
let star: Account;

const profile = where("the followee's profile", () => `/${star.handle}`);

const followersAre = (count: number) => async () => {
	await until(`bobbin should count ${count} followers of ${star.handle}`, 15_000, async () => {
		const { status, body } = await get(
			xrpc(config.bobbinUrl, "org.tangled.graph.countFollows", { subject: star.did })
		);
		return [
			status === 200 && body.count === count,
			`countFollows answered ${status} ${JSON.stringify(body)}`
		];
	});
};

// the follow record has no subject, the followee's did is the rkey
const followedBy = (rkey: () => string) => (ctx: { actor: Account }) => ({
	collection: "org.tangled.graph.follow",
	repo: ctx.actor.did,
	rkey: rkey()
});

flow("following someone and unfollowing them")
	.actor("star")
	.step("remember who is being followed", async (ctx) => {
		star = ctx.actor;
	})
	.actor("fan")

	.open(profile)
	.sees(testid("followersCount", { count: 0 }))
	.click(testid("follow", { following: "false" }))
	.sends(
		followId,
		pds,
		followedBy(() => star.did),
		"put"
	)
	// the button waits on the server, so the state doesn't flip yet
	.sees(testid("follow", { following: "false" }))
	.trace(followId, through(pds, hydrant, bobbin))
	.step("the follow record has no subject, its rkey is the followee", async (ctx) => {
		const { body } = await get(pdsRecordUrl(ctx.actor.did, followId.nsid, star.did));
		expect(Object.keys(body.value).sort()).toEqual(["$type", "createdAt"]);
	})
	.step("bobbin counts one follower", followersAre(1))
	.sees(testid("follow", { following: "true" }))
	.sees(testid("followersCount", { count: 1 }))
	.reload()
	.sees(testid("follow", { following: "true" }))
	.sees(testid("followersCount", { count: 1 }))

	.click(testid("follow", { following: "true" }))
	.sends(
		followId,
		pds,
		followedBy(() => star.did),
		"delete"
	)
	.sees(testid("follow", { following: "true" }))
	.trace(followId, through(pds, hydrant, bobbin))
	.step("bobbin counts no followers", followersAre(0))
	.sees(testid("follow", { following: "false" }))
	.reload()
	.sees(testid("follow", { following: "false" }))
	.sees(testid("followersCount", { count: 0 }));

flow("starring and unstarring a repo")
	.actor("owner")
	.repo()
	.actor("fan")

	.open(page.repo)
	.click(testid("star", { starred: "false" }))
	.sends(starId, pds, starsOwner, "create")
	// optimistic ui, the server hasn't seen the write yet
	.sees(testid("star", { starred: "true" }))
	.sees(starCount, "1")
	.step("bobbin has not counted it", async (ctx) =>
		expect(await bobbin.countStars(ctx.repo.did)).toBe(0)
	)
	.trace(starId, through(pds, hydrant, bobbin))
	.step("bobbin counts one star", async (ctx) =>
		expect(await bobbin.countStars(ctx.repo.did)).toBe(1)
	)
	.reload()
	.sees(testid("star", { starred: "true" }))
	.sees(starCount, "1")

	.click(testid("star", { starred: "true" }))
	.sends(starId, pds, (ctx) => ({ rkey: rkeyOf(ctx, starId) }), "delete")
	.sees(testid("star", { starred: "false" }))
	.sees(starCount, "0")
	.trace(starId, through(pds, hydrant, bobbin))
	.step("bobbin counts no stars", async (ctx) =>
		expect(await bobbin.countStars(ctx.repo.did)).toBe(0)
	)
	.reload()
	.sees(testid("star", { starred: "false" }))
	.sees(starCount, "0");

const subscribed =
	(subject: (ctx: Ctx) => string, state: boolean | "muted") => async (ctx: Ctx) => {
		const { status, body } = await get(
			xrpc(config.bobbinUrl, "org.tangled.feed.subscription.getForActor", {
				actor: ctx.actor.did,
				subject: subject(ctx)
			})
		);
		const answered = `getForActor answered ${status} ${JSON.stringify(body)}`;
		expect(status, answered).toBe(state === false ? 404 : 200);
		if (state !== false) expect(body.ignore === true, answered).toBe(state === "muted");
	};

flow("watching a repo and giving it up again")
	.actor("owner")
	.repo()
	.actor("fan")

	.open(page.repo)
	.click(testid("watch", { subscribed: "false" }))
	.sends(
		subscriptionId,
		pds,
		(ctx) => ({
			record: { subject: { $type: "org.tangled.feed.subscription#repo", did: ctx.repo.did } }
		}),
		"create"
	)
	// the watch button doesn't wait for the server
	.sees(testid("watch", { subscribed: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin))
	.step(
		"bobbin lists the watch",
		subscribed((ctx) => ctx.repo.did, true)
	)
	.reload()
	.sees(testid("watch", { subscribed: "true" }))

	.click(testid("watch", { subscribed: "true" }))
	.sends(subscriptionId, pds, (ctx) => ({ rkey: rkeyOf(ctx, subscriptionId) }), "delete")
	.sees(testid("watch", { subscribed: "false" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin))
	.step(
		"bobbin no longer lists the watch",
		subscribed((ctx) => ctx.repo.did, false)
	)
	.reload()
	.sees(testid("watch", { subscribed: "false" }));

const issueUri = (ctx: Ctx) => ctx.get(ticketId).uri;

flow("subscribing to an issue and unsubscribing again")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "follow along" })
	.actor("fan")

	.open(page.issue(ticketId))
	.click(testid("toggleSubscription", { subscribed: "false" }))
	.sends(
		subscriptionId,
		pds,
		(ctx) => ({
			record: {
				subject: { $type: "org.tangled.feed.subscription#record", uri: issueUri(ctx) }
			}
		}),
		"create"
	)
	// the subscribe button flips before the server answers
	.sees(testid("toggleSubscription", { subscribed: "true", pending: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin))
	.step("bobbin lists the subscription", subscribed(issueUri, true))
	.sees(testid("toggleSubscription", { subscribed: "true" }))
	.reload()
	.sees(testid("toggleSubscription", { subscribed: "true" }))

	// muting puts ignore: true, deleting the record would bring the default notices back
	.click(testid("toggleSubscription", { subscribed: "true" }))
	.sends(
		subscriptionId,
		pds,
		(ctx) => ({ rkey: rkeyOf(ctx, subscriptionId), record: { ignore: true } }),
		"put"
	)
	.sees(testid("toggleSubscription", { subscribed: "false", pending: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin))
	.step("bobbin has the subscription as a mute", subscribed(issueUri, "muted"))
	.sees(testid("toggleSubscription", { subscribed: "false" }))
	.reload()
	.sees(testid("toggleSubscription", { subscribed: "false" }));
