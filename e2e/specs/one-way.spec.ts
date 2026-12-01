import { expect } from "@playwright/test";

import { knotReply, knotReadAs, repos } from "../harness/api";
import { config, type Account } from "../harness/config";
import { flow, page, type Ctx } from "../harness/flow";
import { stamp } from "../harness/net";
import { ownsPrivateRepo } from "../harness/private";

const MANIFEST = "org.tangled.repo.manifest";
const secret = "published once, private never again\n";
const issue = "an issue the firehose has seen";
const FIREHOSE_REASON =
	"a public repo can't be made private because its data is already out on the firehose";

const publicName = new WeakMap<Ctx, string>();
const privateManifestCid = new WeakMap<Ctx, string>();

const manifestWith = async (who: Account, repo: string, change: (record: any) => void) => {
	const current = await knotReadAs(who, repo, "com.atproto.repo.getRecord", {
		repo,
		collection: MANIFEST,
		rkey: "self"
	});
	expect(current.status, JSON.stringify(current.body)).toBe(200);
	const record = current.body.value;
	change(record);
	return { record, swap: current.body.cid as string };
};

flow("a published private repo can't be walked back to private")
	.actor("owner", { login: "ui" })
	.member()
	.open(page.profile)
	.step(
		"the owner has a private repo",
		ownsPrivateRepo({ files: { "secret.txt": secret }, tag: "v1.0", issue })
	)
	.step("the owner publishes it", async (ctx) => {
		const before = await manifestWith(ctx.actor, ctx.repo.did, () => {});
		privateManifestCid.set(ctx, before.swap);
		const { record, swap } = await manifestWith(ctx.actor, ctx.repo.did, (one) => {
			one.visibility = "public";
		});
		const published = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.putRecord", {
			collection: MANIFEST,
			rkey: "self",
			swapRecord: swap,
			record
		});
		expect(published.status, JSON.stringify(published.body)).toBe(200);
	})
	.step("the publish took, the knot answers the manifest as public", async (ctx) => {
		const read = await knotReadAs(ctx.actor, ctx.repo.did, "com.atproto.repo.getRecord", {
			repo: ctx.repo.did,
			collection: MANIFEST,
			rkey: "self"
		});
		expect(read.status, JSON.stringify(read.body)).toBe(200);
		expect(read.body.value.visibility).toBe("public");
	})
	.step("a fresh-swap walk back to private is refused with the firehose reason", async (ctx) => {
		const { record, swap } = await manifestWith(ctx.actor, ctx.repo.did, (one) => {
			one.visibility = "private";
		});
		const back = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.putRecord", {
			collection: MANIFEST,
			rkey: "self",
			swapRecord: swap,
			record
		});
		expect(back.status, JSON.stringify(back.body)).toBe(400);
		expect(back.body?.message).toContain(FIREHOSE_REASON);
	})
	.step("an editor holding the pre-publish cid is refused the same way", async (ctx) => {
		const { record } = await manifestWith(ctx.actor, ctx.repo.did, (one) => {
			one.visibility = "private";
		});
		const replay = await knotReply(ctx.actor, ctx.repo.did, "com.atproto.repo.putRecord", {
			collection: MANIFEST,
			rkey: "self",
			swapRecord: privateManifestCid.get(ctx)!,
			record
		});
		expect(replay.status, JSON.stringify(replay.body)).toBe(400);
		expect(replay.body?.message).toContain(FIREHOSE_REASON);
	});

flow("a private repo can't shadow a public one by case")
	.actor("owner", { login: "ui" })
	.member()
	.open(page.profile)
	.step("the owner makes a public repo", async (ctx) => {
		const made = await repos.create(ctx.actor, `e2e-Case-${stamp()}`);
		expect(made.did).toBeTruthy();
		publicName.set(ctx, made.name);
	})
	.step("a private repo with the same name in lower case is refused", async (ctx) => {
		const refused = await knotReply(ctx.actor, config.knotDid, "org.tangled.repo.createRepo", {
			name: publicName.get(ctx)!.toLowerCase(),
			createdAt: new Date().toISOString(),
			private: true
		});
		expect(refused.status, JSON.stringify(refused.body)).toBe(409);
		expect(refused.body?.message).toContain(
			"repository with that record key already exists for this owner"
		);
	})
	.step("a private repo under a fresh name is fine, the control", async (ctx) => {
		const made = await repos.createPrivate(ctx.actor, `e2e-case-${stamp()}`);
		expect(made.did).toBeTruthy();
	});
