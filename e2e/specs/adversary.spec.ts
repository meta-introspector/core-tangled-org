import { expect } from "@playwright/test";

import { asService, bobbinDid, deliberiDid, mirrorDid, spindleDid } from "../harness/adversary";
import { indexers, knotReply, knotReadAs, repos, tickets, tokenFor } from "../harness/api";
import { config, seeded } from "../harness/config";
import { cloneOverHttps, cloneOverHttpsAs, push } from "../harness/git";
import { knotFirehose } from "../harness/firehose";
import { flow, page, ticketId, type Ctx } from "../harness/flow";
import { request, stamp, until, xrpc } from "../harness/net";
import { ownsPrivateRepo, viewerToken } from "../harness/private";

const ALLOW = "org.tangled.space.indexer.allow";
const REGISTER = "org.tangled.space.registerNotify";
const LIST_SPACES = "org.tangled.space.listSpaces";
const LIST_RECORDS = "com.atproto.repo.listRecords";
const UPLOAD_PACK = "org.tangled.git.uploadPack";

const secret = "the rogue never reads this\n";
const issue = "an issue the rogue never reads";
const nonce = Buffer.from("mochi adversary nonce").toString("base64url");

// a refusal only counts if the same bytes reach the public twin
const twins = new WeakMap<Ctx, { did: string; ticket: { uri: string; cid: string } }>();

flow("a rogue service with a valid identity is refused every path to a private repo")
	.actor("owner", { login: "ui" })
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo with a secret file and an issue",
		ownsPrivateRepo({ files: { "secret.txt": secret }, tag: "v1.0", issue })
	)
	.step("and a public twin carrying the same secrets", async (ctx) => {
		const made = await repos.create(ctx.actor, `e2e-adversary-${stamp()}`);
		await push(ctx.actor, made.did, { "secret.txt": secret });
		twins.set(ctx, { did: made.did, ticket: await tickets.open(ctx.actor, made.did, issue) });
	})
	.step("the firehose carries the twin and never the private repo", async (ctx) => {
		const twin = twins.get(ctx)!;
		await knotFirehose.check(twin.ticket, "create");
		expect(
			knotFirehose.seen(`at://${ctx.repo.did}/org.tangled.repo.manifest/self`),
			"the private repo's manifest must never reach the firehose"
		).toEqual([]);
		expect(knotFirehose.seen(ctx.get(ticketId).uri)).toEqual([]);
	})
	.step("listSpaces answers the rogue like a stranger, never naming the repo", async (ctx) => {
		const rogue = await asService(deliberiDid, config.knotDid, LIST_SPACES);
		const stranger = await request(xrpc(config.knotUrl, LIST_SPACES), {
			token: await tokenFor(seeded.david, config.knotDid, LIST_SPACES)
		});
		expect(rogue.status, JSON.stringify(rogue.body)).toBe(200);
		expect(rogue.body).toEqual(stranger.body);
		expect(JSON.stringify(rogue.body)).not.toContain(ctx.repo.did);
		const owner = await request(xrpc(config.knotUrl, LIST_SPACES), {
			token: await tokenFor(ctx.actor, config.knotDid, LIST_SPACES)
		});
		expect(owner.status, JSON.stringify(owner.body)).toBe(200);
		expect(JSON.stringify(owner.body)).toContain(ctx.repo.did);
	})
	.step("the knot answers the rogue's read like a missing repo, and the mirror reads it", async (ctx) => {
		const params = { repo: ctx.repo.did, collection: "org.tangled.repo.manifest" };
		const rogue = await asService(deliberiDid, ctx.repo.did, LIST_RECORDS, { params });
		const stranger = await request(xrpc(config.knotUrl, LIST_RECORDS, params), {
			token: await tokenFor(seeded.david, ctx.repo.did, LIST_RECORDS)
		});
		expect(rogue.status).toBe(stranger.status);
		expect(rogue.body).toEqual(stranger.body);
		await indexers.refreshLease(ctx.actor, ctx.repo.did);
		const mirror = await asService(mirrorDid, ctx.repo.did, LIST_RECORDS, { params });
		expect(mirror.status, JSON.stringify(mirror.body)).toBe(200);
	})
	.step("the knot refuses to register the rogue for notices", async () => {
		const refused = await asService(deliberiDid, config.knotDid, REGISTER, {
			json: { endpoint: "https://deliberi.tngl.boltless.dev/", token: nonce }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(403);
		expect(refused.body?.message).toContain("only listed indexers can register for notices");
	})
	.step("a stranger can't mint the rogue a read token", async (ctx) => {
		// refusing a stranger must not say the repo exists
		const input = {
			aud: deliberiDid,
			lxm: UPLOAD_PACK,
			exp: Math.floor(Date.now() / 1000) + 55
		};
		const refused = await knotReply(seeded.david, ctx.repo.did, "org.tangled.repo.mintToken", input);
		const missing = await knotReply(
			seeded.david,
			`did:plc:${"mochi".padEnd(24, "a")}`,
			"org.tangled.repo.mintToken",
			input
		);
		expect(refused.status).toBe(missing.status);
		expect(refused.body).toEqual(missing.body);
	})
	.step("a member's mint for the rogue is refused, the listed mirror's is honored", async (ctx) => {
		const mint = {
			lxm: UPLOAD_PACK,
			exp: Math.floor(Date.now() / 1000) + 55
		};
		const rogue = await knotReply(ctx.actor, ctx.repo.did, "org.tangled.repo.mintToken", {
			...mint,
			aud: deliberiDid
		});
		expect(rogue.status, JSON.stringify(rogue.body)).toBe(403);
		expect(rogue.body).not.toHaveProperty("token");
		const listed = await knotReply(ctx.actor, ctx.repo.did, "org.tangled.repo.mintToken", {
			...mint,
			aud: mirrorDid
		});
		expect(listed.status, JSON.stringify(listed.body)).toBe(200);
	})
	.step("bobbin's git proxy answers the rogue like a missing repo, the owner's viewer reads it", async (ctx) => {
		const GET_TREE = "org.tangled.temp.git.getTree";
		const params = { repo: ctx.repo.did, ref: ctx.repo.defaultBranch };
		const rogue = await asService(spindleDid, bobbinDid, GET_TREE, { base: config.bobbinUrl, params });
		const missing = await request(
			xrpc(config.bobbinUrl, GET_TREE, {
				repo: `did:plc:${"mochi".padEnd(24, "a")}`,
				ref: ctx.repo.defaultBranch
			}),
			{}
		);
		expect(rogue.status, JSON.stringify(rogue.body)).toBe(404);
		expect(rogue.body).toEqual(missing.body);
		const token = await viewerToken(ctx.actor);
		const reader = await until("bobbin should show the owner the tree", 60_000, async () => {
			const reply = await request(xrpc(config.bobbinUrl, GET_TREE, params), {
				headers: { "x-tangled-viewer": token }
			});
			return [reply.status === 200, `getTree answered ${reply.status}`, reply.status];
		});
		expect(reader).toBe(200);
	})
	.step("git over https refuses no credentials and a cross-repo token, honors this repo's", async (ctx) => {
		const url = `${config.knotUrl}/${ctx.repo.did}`;
		await expect(cloneOverHttps(url)).rejects.toThrow();
		const twin = twins.get(ctx)!;
		const foreign = await tokenFor(ctx.actor, twin.did, UPLOAD_PACK);
		await expect(
			cloneOverHttpsAs(url, foreign, "secret.txt")
		).rejects.toThrow();
		const own = await tokenFor(ctx.actor, ctx.repo.did, UPLOAD_PACK);
		const cloned = await cloneOverHttpsAs(url, own, "secret.txt");
		expect(cloned.content).toBe(secret);
	});

flow("the owner can't arm a service that doesn't listen as an indexer")
	.actor("owner", { login: "ui" })
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo",
		ownsPrivateRepo({ files: { "secret.txt": secret }, tag: "v1.0", issue })
	)
	.step("listing the rogue is refused, it publishes no indexer service", async (ctx) => {
		const refused = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.createRecord", {
			collection: ALLOW,
			rkey: deliberiDid,
			record: { $type: ALLOW, lxm: [LIST_RECORDS] }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain(
			"publishes no #tangled_indexer service, so it can't be an indexer"
		);
	})
	.step("a did that doesn't resolve is refused too", async (ctx) => {
		const ghost = `did:web:mochi-rogue-${stamp()}.tngl.boltless.dev`;
		const refused = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.createRecord", {
			collection: ALLOW,
			rkey: ghost,
			record: { $type: ALLOW, lxm: [LIST_RECORDS] }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain("doesn't resolve to a did document");
	})
	.step("the mirror the repo already lists is the control, and rewriting it is a no-op", async (ctx) => {
		const listed = await knotReadAs(ctx.actor, ctx.repo.did, LIST_RECORDS, {
			repo: ctx.repo.did,
			collection: ALLOW
		});
		const entry = listed.body?.records?.find((record: any) => record.uri.endsWith(mirrorDid));
		expect(entry, "a new private repo lists the mirror").toBeTruthy();
		expect(JSON.stringify(entry.value)).toContain(LIST_RECORDS);
		const current = await knotReadAs(ctx.actor, ctx.repo.did, "com.atproto.repo.getRecord", {
			repo: ctx.repo.did,
			collection: ALLOW,
			rkey: mirrorDid
		});
		const rewrote = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.putRecord", {
			collection: ALLOW,
			rkey: mirrorDid,
			swapRecord: current.body.cid,
			record: entry.value
		});
		expect(rewrote.status, JSON.stringify(rewrote.body)).toBe(200);
	})
	.step("an indexer entry carrying a write method is refused", async (ctx) => {
		const refused = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.createRecord", {
			collection: ALLOW,
			rkey: spindleDid,
			record: { $type: ALLOW, lxm: ["org.tangled.repo.deleteRepo"] }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain("isn't one");
	});

flow("a listed syncer's notify endpoint over http or a private address is refused")
	.actor("owner", { login: "ui" })
	.member()
	.step("an https endpoint on a public host passes the guard and fails only at the live check", async () => {
		const refused = await asService(mirrorDid, config.knotDid, REGISTER, {
			json: { endpoint: config.knotUrl, token: nonce }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain("the endpoint didn't confirm the notify token");
		expect(refused.body?.message).not.toContain("non-https");
	})
	.step("an http endpoint is refused outright, whatever its host", async () => {
		const refused = await asService(mirrorDid, config.knotDid, REGISTER, {
			json: { endpoint: "http://mirror.tngl.boltless.dev/", token: nonce }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain("refusing to resolve over non-https endpoint");
	})
	.step("a private address is refused outright", async () => {
		const refused = await asService(mirrorDid, config.knotDid, REGISTER, {
			json: { endpoint: "https://127.0.0.1:9/", token: nonce }
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(400);
		expect(refused.body?.message).toContain("refusing to resolve non-public address 127.0.0.1");
	});
