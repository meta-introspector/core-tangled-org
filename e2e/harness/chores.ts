import { spawn } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

import { accounts, alreadyGone, erase, quotas, repos } from "./api";
import type { Account } from "./config";
import { forgetKey } from "./git";
import { partsOf, type Written } from "./net";
import type { Slot } from "./vocabulary";

export type Chore =
	| { kind: "record"; by: Account; uri: string }
	| { kind: "repo"; owner: Account; made: { did: string; name: string; private?: true } }
	| { kind: "limit"; by: Account; did: string; resource: string }
	| { kind: "member"; account: Account }
	| { kind: "account"; account: Account };

interface Entry {
	pid: number;
	label: string;
	chore: Chore;
}

interface Undo {
	label: string;
	id: string;
	chore: Chore;
}

export const LEDGER = resolve(".auth/chores");

// flows take minutes, so an old chore with a live pid means that pid got reused
const STALE_MS = 60 * 60_000;

const alive = (pid: number) => {
	try {
		process.kill(pid, 0);
		return true;
	} catch (cause) {
		return (cause as NodeJS.ErrnoException).code === "EPERM";
	}
};

const stillOwes = (pid: number, id: string) =>
	alive(pid) && Date.now() - Number(id.slice(0, 13)) < STALE_MS;

let counter = 0;

// on disk before this returns, so a kill right after can't lose it
export const owe = (label: string, chore: Chore) => {
	mkdirSync(LEDGER, { recursive: true });
	// the counter keeps same-millisecond chores in order, newest first on replay
	const stamp = Date.now().toString().padStart(13, "0");
	const id = `${stamp}-${process.pid}-${String(counter++).padStart(6, "0")}`;
	const entry: Entry = { pid: process.pid, label, chore };
	writeFileSync(resolve(LEDGER, `${id}.tmp`), JSON.stringify(entry));
	renameSync(resolve(LEDGER, `${id}.tmp`), resolve(LEDGER, `${id}.json`));
	return id;
};

export const settled = (id: string) => rmSync(resolve(LEDGER, `${id}.json`), { force: true });

// someone else may have finished it already, so gone counts as done
const unlessGone = async (what: () => Promise<unknown>) => {
	try {
		await what();
	} catch (cause) {
		if (!alreadyGone(cause)) throw cause;
	}
};

const perform = async (chore: Chore) => {
	switch (chore.kind) {
		case "record":
			return unlessGone(() => erase(chore.by, chore));
		case "repo":
			return unlessGone(() => repos.remove(chore.owner, chore.made));
		case "limit":
			return quotas.unset(chore.did, chore.resource);
		case "member":
			return unlessGone(() => accounts.removeMember(chore.account));
		case "account":
			try {
				await unlessGone(() => accounts.remove(chore.account));
			} finally {
				await forgetKey(chore.account);
			}
	}
};

const ownerOf = (chore: Chore) =>
	"by" in chore ? chore.by : "owner" in chore ? chore.owner : chore.account;

// an account goes last, and once it's gone nothing it owns can be reached, so it waits
export const holdsUp = (chore: Chore, failed: Set<string>) =>
	(chore.kind === "member" || chore.kind === "account") && failed.has(chore.account.did);

export const replay = async (whose: "mine" | "dead") => {
	const failed: string[] = [];
	const failedFor = new Set<string>();
	mkdirSync(LEDGER, { recursive: true });
	const names = readdirSync(LEDGER).sort().reverse();
	for (const name of names) {
		const path = resolve(LEDGER, name);
		const pid = Number(name.split("-")[1]);
		if (name.endsWith(".tmp")) {
			// a tmp file means the process died before the rename, so it never reached the ledger
			if (whose === "dead" && !alive(pid)) rmSync(path, { force: true });
			continue;
		}
		let entry: Entry;
		try {
			entry = JSON.parse(readFileSync(path, "utf8"));
		} catch (cause) {
			// its owner can settle it between the listing and the read
			if ((cause as NodeJS.ErrnoException).code === "ENOENT") continue;
			failed.push(`${name}: the ledger entry can't be read, ${String(cause).slice(0, 100)}`);
			continue;
		}
		if (whose === "mine" ? entry.pid !== process.pid : stillOwes(entry.pid, name)) continue;
		if (holdsUp(entry.chore, failedFor)) continue;
		try {
			await perform(entry.chore);
			rmSync(path, { force: true });
		} catch (cause) {
			failedFor.add(ownerOf(entry.chore).did);
			failed.push(`${entry.label}: ${String(cause).slice(0, 200)}`);
		}
	}
	return failed;
};

// stopped from outside, a worker is killed a moment later, long before its tidying is done. so a
// process in its own session waits for it to go and replays what it still owed
let hooked = false;
let helped = false;
const tidyFromOutside = () => {
	if (helped) return;
	helped = true;
	spawn("pnpm", ["exec", "playwright", "test", "--project=sweep", "tidy.spec.ts"], {
		detached: true,
		stdio: "ignore",
		env: {
			...process.env,
			E2E_SWEEP: "1",
			E2E_SHARED_BROWSER: "0",
			E2E_TIDY_FOR: `${process.pid}`
		}
	}).unref();
};

const tidyWhenStopped = () => {
	if (hooked) return;
	hooked = true;
	for (const signal of ["SIGTERM", "SIGHUP"] as const) {
		process.once(signal, () => {
			tidyFromOutside();
			void replay("mine").finally(() => process.exit(1));
		});
	}
	// a runner killed by the second ctrl+c leaves its workers to disconnect, with no signal at all
	process.once("disconnect", () => {
		const owed = readdirSync(LEDGER).some((name) => name.split("-")[1] === `${process.pid}`);
		if (owed) tidyFromOutside();
	});
};

export class Tidy {
	private undo: Undo[] = [];
	private closed = false;
	private erasers = new Map<Slot, Account>();
	private owedUris = new Set<string>();
	private repoOwners = new Map<string, Account>();

	constructor() {
		tidyWhenStopped();
	}

	// a step still running at timeout lands after close, so it is tried right now
	add(label: string, chore: Chore) {
		if (chore.kind === "repo") this.repoOwners.set(chore.made.did, chore.owner);
		const entry = { label, id: owe(label, chore), chore };
		if (!this.closed) {
			this.undo.unshift(entry);
			return;
		}
		void this.attempt(entry).then((failure) => {
			if (failure) console.warn("could not tidy up late:", failure);
		});
	}

	private async attempt({ label, id, chore }: Undo) {
		try {
			await perform(chore);
			settled(id);
		} catch (cause) {
			return `${label}: ${String(cause).slice(0, 300)}`;
		}
	}

	// the first account to write to a slot erases every record version of it, except in a run's
	// repo, where only a collaborator may erase, so its owner does
	record(slot: Slot, by: Account, written: Written) {
		if (this.owedUris.has(written.uri)) return;
		this.owedUris.add(written.uri);
		if (!this.erasers.has(slot)) this.erasers.set(slot, by);
		this.add(`${slot.nsid} record`, {
			kind: "record",
			by: this.repoOwners.get(partsOf(written.uri).repo) ?? this.erasers.get(slot)!,
			uri: written.uri
		});
	}

	slotHasEraser(slot: Slot) {
		return this.erasers.has(slot);
	}

	// a leftover throws, so a leak fails the test instead of only logging
	async close() {
		this.closed = true;
		const failedFor = new Set<string>();
		const leftovers: string[] = [];
		for (const entry of this.undo) {
			if (holdsUp(entry.chore, failedFor)) continue;
			const failure = await this.attempt(entry);
			if (!failure) continue;
			failedFor.add(ownerOf(entry.chore).did);
			leftovers.push(failure);
		}
		if (leftovers.length) throw new Error(`could not tidy up:\n  ${leftovers.join("\n  ")}`);
	}
}
