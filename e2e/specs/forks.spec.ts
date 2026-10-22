import { expect } from "@playwright/test";

import {
	bobbin,
	type Ctx,
	flow,
	hydrant,
	knotCopy,
	manifestId,
	not,
	page,
	pds,
	target,
	testid,
	through,
	where
} from "../harness/flow";
import { until } from "../harness/net";

const files = { "README.md": "hello from e2e\n" };

let upstream = { did: "", handle: "", name: "" };
let fork = { handle: "", name: "" };
const noteFork = async (ctx: Ctx) => {
	fork = { handle: ctx.actor.handle, name: ctx.repo.name };
};
const noteUpstream = async (ctx: Ctx) => {
	upstream = { did: ctx.repo.did, handle: ctx.actor.handle, name: ctx.repo.name };
};

const upstreamPage = where("the upstream's page", () => `/${upstream.handle}/${upstream.name}`);
const forksPage = where(
	"the upstream's forks page",
	() => `/${upstream.handle}/${upstream.name}/forks`
);
const forksCount = testid("forks");
const forkForm = where("the fork form", (ctx) => `${ctx.repo.path}/fork`);

const forkCard = target("the fork's card", (tab) =>
	tab.locator(`[data-component="RepoCardContent"] a[href="/${fork.handle}/${fork.name}"]`).first()
);

const bobbinListsTheFork = async (ctx: Ctx) => {
	const forkUri = `at://${ctx.repo.did}/org.tangled.repo.manifest/self`;
	await until(`bobbin should list ${forkUri} as a fork of ${upstream.did}`, 20_000, async () => {
		const listed = await bobbin.listForks(upstream.did);
		const counted = await bobbin.countForks(upstream.did);
		const item = listed.items?.find((one: { uri: string }) => one.uri === forkUri);
		return [
			Boolean(item) && listed.total === counted && counted === listed.items.length,
			`listForks said ${JSON.stringify(listed)}, countForks ${counted}`,
			item
		];
	});
	const { items } = await bobbin.listForks(upstream.did);
	expect(items).toHaveLength(1);
	expect(items[0].value.source).toMatchObject({ did: upstream.did });
	expect(items[0].value.declaration).toMatchObject({
		owner: ctx.actor.did,
		name: ctx.repo.name
	});
};

flow("a repo nobody forked has an empty forks page")
	.actor("owner")
	.repo()
	.push(files)
	.step("note the upstream", noteUpstream)
	.step("bobbin lists no forks and counts none", async () => {
		const listed = await bobbin.listForks(upstream.did);
		expect(listed.items).toEqual([]);
		expect(await bobbin.countForks(upstream.did)).toBe(0);
	})
	.open(upstreamPage)
	.sees(forksCount, "0")
	.click(forksCount)
	.at(forksPage)
	.sees(testid("emptyState"))
	.reload()
	.sees(testid("emptyState"));

flow("a fork shows on the upstream's forks page")
	.actor("owner")
	.repo()
	.push(files)
	.step("note the upstream", noteUpstream)

	.actor("forker")
	.member()
	.open(upstreamPage)
	.click(testid("fork"))
	.at(forkForm)
	.click(testid("submit"))
	.traceNewRepo((ctx) => ctx.repo.name, through(pds, hydrant, bobbin))
	.step("note the fork", noteFork)
	.follow(manifestId, through(knotCopy, hydrant, bobbin))
	.step("bobbin lists the fork and agrees with its count", bobbinListsTheFork)

	.open(upstreamPage)
	.sees(forksCount, "1")
	.click(forksCount)
	.at(forksPage)
	.sees(forkCard)
	.sees(not(testid("emptyState")))
	.reload()
	.sees(forkCard)

	.actor("owner")
	.open(forksPage)
	.sees(forkCard);
