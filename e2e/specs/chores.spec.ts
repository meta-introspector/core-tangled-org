import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

import { expect, test } from "@playwright/test";

import { accounts, alreadyGone, getOk } from "../harness/api";
import { type Chore, holdsUp, LEDGER, owe, replay, settled } from "../harness/chores";
import { config } from "../harness/config";
import { xrpc } from "../harness/net";

const exists = async (did: string) => {
	try {
		await getOk(xrpc(config.pdsUrl, "com.atproto.repo.describeRepo", { repo: did }));
		return true;
	} catch {
		return false;
	}
};

// above the pid limit, so no live process can own it
const DEAD = 2 ** 22 + 1;
const asDead = (id: string) => {
	const path = resolve(LEDGER, `${id}.json`);
	const entry = JSON.parse(readFileSync(path, "utf8"));
	writeFileSync(path, JSON.stringify({ ...entry, pid: DEAD }));
};

test("a dead run's chores are replayed and a live one's are left alone", async () => {
	test.setTimeout(60_000);
	const left = await accounts.create("dead");
	const live = await accounts.create("live");
	try {
		asDead(owe("account of a run that was killed", { kind: "account", account: left }));
		owe("account of this run", { kind: "account", account: live });

		expect(await replay("dead")).toEqual([]);
		expect(await exists(left.did)).toBe(false);
		expect(await exists(live.did)).toBe(true);

		expect(await replay("mine")).toEqual([]);
		expect(await exists(live.did)).toBe(false);
		owe("the same account again", { kind: "account", account: live });
		expect(await replay("mine")).toEqual([]);
	} finally {
		for (const account of [left, live]) await accounts.remove(account).catch(() => {});
	}
});

test("the newest chore is done first, even inside one millisecond", () => {
	const ids = Array.from({ length: 100 }, (_, i) =>
		owe(`chore ${i}`, { kind: "member", account: { name: "x", handle: "x", did: `did:${i}` } })
	);
	try {
		expect([...ids].sort().reverse()).toEqual([...ids].reverse());
	} finally {
		ids.forEach(settled);
	}
});

test("an account stays while one of its chores has failed", () => {
	const alice = { name: "a", handle: "a", did: "did:a" };
	const bob = { name: "b", handle: "b", did: "did:b" };
	const failed = new Set([alice.did]);
	const record: Chore = { kind: "record", by: alice, uri: "at://x/y/z" };
	expect(holdsUp({ kind: "account", account: alice }, failed)).toBe(true);
	expect(holdsUp({ kind: "member", account: alice }, failed)).toBe(true);
	expect(holdsUp({ kind: "account", account: bob }, failed)).toBe(false);
	expect(holdsUp(record, failed)).toBe(false);
});

test("only a service saying it is gone counts as gone", () => {
	expect(alreadyGone(new Error('knot getRecord answered 400 {"error":"RepoNotFound"}'))).toBe(
		true
	);
	expect(alreadyGone(new Error("the knot has no at://x/y/z to erase"))).toBe(true);
	expect(alreadyGone(new Error("pds refused a's login: 401 AuthenticationRequired"))).toBe(true);
	expect(alreadyGone(new Error("pds refused a's login: 429 RateLimitExceeded"))).toBe(false);
	expect(alreadyGone(new Error("GET https://pds: ECONNREFUSED"))).toBe(false);
});
