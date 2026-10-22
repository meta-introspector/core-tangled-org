import { expect } from "@playwright/test";

import { comments, pdsCall } from "../harness/api";
import { type Account, config } from "../harness/config";
import {
	bobbin,
	commentId,
	type Ctx,
	deliberi,
	flow,
	type Flow,
	followId,
	hydrant,
	knot,
	not,
	page,
	pds,
	pullId,
	record,
	rkeyOf,
	starCount,
	starId,
	subscriptionId,
	type Slot,
	target,
	testid,
	text,
	through,
	ticketId,
	type Where,
	where,
	within
} from "../harness/flow";
import { get, until, xrpc } from "../harness/net";
import { aboutOf, type Notice, noticesMadeFrom, noticesOf } from "../harness/services";
import {
	deletesIssue,
	fanOpened,
	fanPulled,
	made,
	mergesThrough,
	note as comment,
	pdsRecordUrl,
	recall,
	remember,
	theFan,
	theOwner
} from "../harness/shared";
import { type Follow } from "../harness/lexicons";

const noticeFor = async (
	ctx: Ctx,
	type: string,
	about: (notice: Notice) => boolean,
	who: Account = ctx.actor
) =>
	until(`deliberi should list a ${type} notice for ${who.handle}`, 20_000, async () => {
		const found = (await noticesOf(who)).filter(
			(notice) => notice.type === type && about(notice)
		);
		return [
			found.length > 0,
			`it lists ${JSON.stringify((await noticesOf(who)).map((notice) => notice.type))}`,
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

const peopleTab = (label: string, tab: "followers" | "following") =>
	where(`the ${label}'s ${tab} tab`, (ctx) => `/${recall(ctx, label).handle}?tab=${tab}`);
// a card bobbin didn't enrich still renders, as handle.invalid with no counts
const personCard = (label: string, counts: { followers: number; following: number }) =>
	target(
		`the ${label}'s card, ${counts.followers} followers and ${counts.following} following`,
		(tab, ctx) =>
			testid("person", { handle: recall(ctx, label).handle, ...counts }).locate(tab, ctx)
	);

flow("the following and followers tabs name both ends of a follow")
	.actor("star")
	.step("remember the star", remember("star"))
	.actor("fan")
	.step("remember the fan", remember("fan"))
	.step("the fan follows the star", async (ctx) => {
		const written = await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
			collection: followId.nsid,
			rkey: recall(ctx, "star").did,
			record: { $type: followId.nsid, createdAt: new Date().toISOString() } satisfies Follow
		});
		await bobbin.indexed(written);
	})

	.open(peopleTab("fan", "following"))
	.sees(personCard("star", { followers: 1, following: 0 }))
	.open(peopleTab("star", "followers"))
	.sees(personCard("fan", { followers: 0, following: 1 }));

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

// state changes match by ticket, comments by their own uri
interface Told {
	type: string;
	slot: Slot;
	from?: true;
}

const isTold = (ctx: Ctx, told: Told) => (notice: Notice) =>
	notice.type === told.type &&
	(told.from ? notice.uri : aboutOf(notice)) === ctx.get(told.slot).uri;

const q = JSON.stringify;
const noticeRow = (told: Told) =>
	target(`the ${told.type} notice`, (tab, ctx) => {
		const uri = told.from ? `[data-uri=${q(ctx.get(told.slot).uri)}]` : "";
		return tab
			.locator(`[data-testid="notificationRow"][data-type=${q(told.type)}]${uri}`)
			.filter({ visible: true })
			.first();
	});
const noticeOpener = (told: Told) =>
	target(`the link of the ${told.type} notice`, (tab, ctx) =>
		noticeRow(told).locate(tab, ctx).locator('[data-testid="notificationPhraseLink"]')
	);

const toldTo =
	(told: Told, who: (ctx: Ctx) => Account, actor: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
		const notice = await noticeFor(ctx, told.type, isTold(ctx, told), who(ctx));
		expect(notice.actorDid).toBe(actor(ctx).did);
		expect(notice.read).toBe(false);
	};

// a missing notice only proves something if someone else got one
const toldNobody = (told: Told, who: (ctx: Ctx) => Account) => async (ctx: Ctx) => {
	const found = (await noticesOf(who(ctx))).filter(isTold(ctx, told));
	expect(found, `${who(ctx).name}'s ${told.type} notices`).toEqual([]);
};

const markedRead = (told: Told) => async (ctx: Ctx) => {
	await until(`deliberi should list the ${told.type} notice as read`, 10_000, async () => {
		const found = (await noticesOf(ctx.actor)).find(isTold(ctx, told));
		return [found?.read === true, `it lists ${JSON.stringify(found)}`];
	});
};

const landsOn = (here: Where) => (flow: Flow) => flow.at(here).sees(testid("ticketTitle"));
// pull pages can have a version after the path
const landsUnder = (here: Where) => (flow: Flow) =>
	flow.step(`the notice opens ${here.describe}`, async (ctx) => {
		const path = here.path(ctx).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
		await expect(ctx.page).toHaveURL(new RegExp(`^${config.webUrl}${path}(/|$)`));
		await expect(testid("ticketTitle").locate(ctx.page, ctx)).toBeVisible();
	});

const opensNotice = (told: Told, unread: number, lands: (flow: Flow) => Flow) => (flow: Flow) =>
	flow
		.open(notices)
		.sees(noticeRow(told))
		.sees(bell(unread))
		.click(noticeOpener(told))
		.use(lands)
		.step(`deliberi lists the ${told.type} notice as read`, markedRead(told))
		.sees(bell(unread - 1));

// a missing row only proves something once the control row shows the list loaded
const notAmongNotices = (control: Told, missing: Told) => (flow: Flow) =>
	flow
		.open(notices)
		.sees(noticeRow(control))
		.sees(not(noticeRow(missing)));

const deliberiToo = through(knot, hydrant, bobbin, deliberi);

const closed = { type: "issue_closed", slot: ticketId } satisfies Told;
const reopened = { type: "issue_reopen", slot: ticketId } satisfies Told;
const issueOpened = { type: "issue_created", slot: ticketId } satisfies Told;
const toggle = (subscribed: boolean) =>
	testid("toggleSubscription", { subscribed: String(subscribed) });

fanOpened("closing and reopening an issue tells whoever opened it and not whoever did it")
	.open(page.issue(ticketId))
	.changeState(
		ticketId,
		"closed",
		testid("requestStateChange", { state: "open" }),
		testid("requestStateChange", { state: "closed" }),
		deliberiToo
	)
	.step(
		"deliberi made the fan an issue_closed notice naming the owner",
		toldTo(closed, theFan, theOwner)
	)
	.step("deliberi made the owner none", toldNobody(closed, theOwner))
	.use(notAmongNotices(issueOpened, closed))
	.actor("fan")
	.use(opensNotice(closed, 1, landsOn(page.issue(ticketId))))

	.actor("owner")
	.open(page.issue(ticketId))
	.changeState(
		ticketId,
		"open",
		testid("requestStateChange", { state: "closed" }),
		testid("requestStateChange", { state: "open" }),
		deliberiToo
	)
	.step(
		"deliberi made the fan an issue_reopen notice naming the owner",
		toldTo(reopened, theFan, theOwner)
	)
	.step("deliberi made the owner none", toldNobody(reopened, theOwner))
	.use(notAmongNotices(issueOpened, reopened))
	.actor("fan")
	.use(opensNotice(reopened, 1, landsOn(page.issue(ticketId))));

const merged = { type: "pull_merged", slot: pullId } satisfies Told;
const pullClosed = { type: "pull_closed", slot: pullId } satisfies Told;
const pullReopened = { type: "pull_reopen", slot: pullId } satisfies Told;
const pullOpened = { type: "pull_created", slot: pullId } satisfies Told;

fanPulled("merging a pull tells whoever opened it and not whoever merged it")
	.open(page.pull(pullId))
	.use(mergesThrough(deliberiToo))
	.step(
		"deliberi made the fan a pull_merged notice naming the owner",
		toldTo(merged, theFan, theOwner)
	)
	.step("deliberi made the owner none", toldNobody(merged, theOwner))
	.use(notAmongNotices(pullOpened, merged))
	.actor("fan")
	.use(opensNotice(merged, 1, landsUnder(page.pull(pullId))));

fanPulled("closing and reopening a pull tells whoever opened it and not whoever did it")
	.open(page.pull(pullId))
	.changeState(pullId, "closed", testid("requestClose"), testid("changeState"), deliberiToo)
	.step(
		"deliberi made the fan a pull_closed notice naming the owner",
		toldTo(pullClosed, theFan, theOwner)
	)
	.step("deliberi made the owner none", toldNobody(pullClosed, theOwner))
	.use(notAmongNotices(pullOpened, pullClosed))
	.actor("fan")
	.use(opensNotice(pullClosed, 1, landsUnder(page.pull(pullId))))

	.actor("owner")
	.open(page.pull(pullId))
	.changeState(pullId, "open", testid("changeState"), testid("requestClose"), deliberiToo)
	.step(
		"deliberi made the fan a pull_reopen notice naming the owner",
		toldTo(pullReopened, theFan, theOwner)
	)
	.step("deliberi made the owner none", toldNobody(pullReopened, theOwner))
	.use(notAmongNotices(pullOpened, pullReopened))
	.actor("fan")
	.use(opensNotice(pullReopened, 1, landsUnder(page.pull(pullId))));

const aComment = record("org.tangled.feed.comment");
const anotherComment = record("org.tangled.feed.comment");

// comments through the api, so the page sends nothing this flow could check
const commentsAs = (slot: Slot, words: string) => async (ctx: Ctx) => {
	const written = made(
		`${ctx.actor.name} commenting`,
		await comments.add(ctx.actor, ctx.repo.did, ctx.get(ticketId), words)
	);
	ctx.adopt(slot, written);
	await bobbin.indexed(written);
};

const newComment = within(testid("commentEditor", { mode: "new" }), testid("body"));
const submitComment = within(testid("commentEditor", { mode: "new" }), testid("submit"));

const hasIgnore = (muted: boolean) => async (ctx: Ctx) => {
	const { body } = await get(
		pdsRecordUrl(ctx.actor.did, subscriptionId.nsid, rkeyOf(ctx, subscriptionId))
	);
	expect(body.value.ignore === true, JSON.stringify(body.value)).toBe(muted);
};

const firstComment = { type: "issue_commented", slot: aComment, from: true } satisfies Told;
const secondComment = { type: "issue_commented", slot: anotherComment, from: true } satisfies Told;
const theAuthor = (ctx: Ctx) => recall(ctx, "author");
const fanFollowsAuthor = async (ctx: Ctx) => {
	const written = await pdsCall(ctx.actor, "com.atproto.repo.putRecord", {
		collection: followId.nsid,
		rkey: theAuthor(ctx).did,
		record: { $type: followId.nsid, createdAt: new Date().toISOString() } satisfies Follow
	});
	await bobbin.indexed(written);
};
const followed = { type: "followed", slot: followId } satisfies Told;

flow("an author who mutes their own issue hears no comments until they comment again")
	.actor("owner")
	.step("remember the owner", remember("owner"))
	.repo()
	.actor("author")
	.step("remember the author", remember("author"))
	.open(page.newIssue)
	.fill(testid("title"), issueTitle)
	.click(testid("submit"))
	.trace(ticketId, deliberiToo)
	// opening subscribes the author, so this record exists to mute
	.trace(subscriptionId, through(pds, hydrant, bobbin, deliberi))
	.open(page.issue(ticketId))
	.sees(toggle(true))
	.click(toggle(true))
	.sends(
		subscriptionId,
		pds,
		(ctx) => ({ rkey: rkeyOf(ctx, subscriptionId), record: { ignore: true } }),
		"put"
	)
	.sees(testid("toggleSubscription", { subscribed: "false", pending: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin, deliberi))
	.step("bobbin has the subscription as a mute", subscribed(issueUri, "muted"))
	.sees(toggle(false))

	.actor("fan")
	.step("remember the fan", remember("fan"))
	.step("the fan comments", commentsAs(aComment, "while muted"))
	.follow(aComment, through(deliberi))
	.step("the fan follows the author, a notice the mute doesn't touch", fanFollowsAuthor)
	.actor("owner")
	.step("deliberi told the owner about the comment", toldTo(firstComment, theOwner, theFan))
	.actor("author")
	.step("deliberi told the author about the follow, so it had caught up", async (ctx) => {
		await noticeFor(ctx, "followed", (n) => n.actorDid === recall(ctx, "fan").did);
	})
	.step("deliberi made the muted author no notice from the comment", async (ctx) => {
		expect(await noticesMadeFrom(ctx.get(aComment).uri, [ctx.actor])).toEqual([]);
	})
	.open(notices)
	.sees(noticeRow(followed))
	.sees(not(noticeRow(firstComment)))
	.open(page.issue(ticketId))
	.fill(newComment, comment)
	.click(submitComment)
	.trace(commentId, deliberiToo)
	.trace(subscriptionId, through(pds, hydrant, bobbin, deliberi))
	.step("the subscription record lost its ignore", hasIgnore(false))
	.step("bobbin lists the subscription as live", subscribed(issueUri, true))
	.sees(toggle(true))
	.reload()
	.sees(toggle(true))

	.actor("fan")
	.step("the fan comments again", commentsAs(anotherComment, "now they are back"))
	.follow(anotherComment, through(deliberi))
	.actor("author")
	.step(
		"deliberi told the author about the second comment",
		toldTo(secondComment, theAuthor, theFan)
	)
	.use(opensNotice(secondComment, 2, landsOn(page.issue(ticketId))));

const theOther = (ctx: Ctx) => recall(ctx, "other");

fanOpened("an owner who mutes an issue on their repo hears no comments until they unmute it")
	.open(page.issue(ticketId))
	// no subscription row, but the owner still gets told
	.step("bobbin has no subscription for the owner", subscribed(issueUri, false))
	.sees(toggle(true))
	.click(toggle(true))
	.sends(
		subscriptionId,
		pds,
		(ctx) => ({
			record: {
				ignore: true,
				subject: { $type: "org.tangled.feed.subscription#record", uri: issueUri(ctx) }
			}
		}),
		"create"
	)
	.sees(testid("toggleSubscription", { subscribed: "false", pending: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin, deliberi))
	.step("bobbin has the subscription as a mute", subscribed(issueUri, "muted"))
	.reload()
	.sees(toggle(false))

	.actor("other")
	.step("remember the other", remember("other"))
	.step("the other comments", commentsAs(aComment, "while the owner is muted"))
	.follow(aComment, through(deliberi))
	.actor("fan")
	.step("deliberi told the fan who opened it", toldTo(firstComment, theFan, theOther))
	.actor("owner")
	.step(
		"deliberi made the muted owner no notice from the comment",
		toldNobody(firstComment, theOwner)
	)
	.use(notAmongNotices(issueOpened, firstComment))
	.actor("fan")
	.use(opensNotice(firstComment, 1, landsOn(page.issue(ticketId))))

	.actor("owner")
	.open(page.issue(ticketId))
	.sees(toggle(false))
	.click(toggle(false))
	.sends(subscriptionId, pds, (ctx) => ({ rkey: rkeyOf(ctx, subscriptionId) }), "put")
	.sees(testid("toggleSubscription", { subscribed: "true", pending: "true" }))
	.trace(subscriptionId, through(pds, hydrant, bobbin, deliberi))
	.step("the subscription record lost its ignore", hasIgnore(false))
	.step("bobbin lists the subscription as live", subscribed(issueUri, true))

	.actor("other")
	.step("the other comments again", commentsAs(anotherComment, "now the owner is back"))
	.follow(anotherComment, through(deliberi))
	.actor("owner")
	.step(
		"deliberi told the owner about the second comment",
		toldTo(secondComment, theOwner, theOther)
	)
	// the mute visit already marked the created notice read
	.use(opensNotice(secondComment, 1, landsOn(page.issue(ticketId))));

flow(
	"an issue's author and the repo's owner start out subscribed with no record, a stranger doesn't"
)
	.actor("fan")
	.step("remember the fan", remember("fan"))
	.actor("owner")
	.repo()
	.actor("fan")
	.ticket(ticketId, { title: "opened through the api" })

	.actor("owner")
	.open(page.issue(ticketId))
	.sees(toggle(true))
	.step("bobbin has no subscription for the owner", subscribed(issueUri, false))
	.actor("fan")
	.open(page.issue(ticketId))
	.sees(toggle(true))
	.step("bobbin has no subscription for the author", subscribed(issueUri, false))
	.actor("other")
	.open(page.issue(ticketId))
	.sees(toggle(false))
	.step("bobbin has no subscription for the stranger", subscribed(issueUri, false));
