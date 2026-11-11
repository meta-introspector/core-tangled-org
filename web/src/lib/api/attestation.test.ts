import { now } from "@atcute/tid";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import type { AttestationSubject, PendingAttestation } from "#lib/api/attestation.ts";
import { atUriOf, cidOf, didOf, gitOidOf, knotOf } from "#lib/api/syntax.ts";

vi.mock("$app/env", () => ({ browser: true }));

const agent = { sub: "did:plc:writer" } as unknown as OAuthUserAgent;

const store = new Map<string, string>();
const fakeStorage = {
	getItem: (key: string) => store.get(key) ?? null,
	setItem: (key: string, value: string) => void store.set(key, value),
	removeItem: (key: string) => void store.delete(key),
	key: (index: number) => [...store.keys()][index] ?? null,
	get length() {
		return store.size;
	}
};

const settledPrefix = "tangled:attestations:settled:did:plc:writer:";

const subject: AttestationSubject = {
	uri: atUriOf("at://did:web:knot.test:repo/org.tangled.track.ticket/3labc"),
	cid: cidOf("bafyreimister" + "a".repeat(46))
};
const other: AttestationSubject = {
	uri: atUriOf(`${subject.uri}2`),
	cid: cidOf("bafyreimagoo" + "a".repeat(47))
};

interface Written {
	rkey: string;
	record: Record<string, unknown>;
}

type PutRecord = (rkey?: string, record?: unknown) => Promise<unknown>;

const succeed: PutRecord = async () => undefined;

const loadWith = async (putRecord: PutRecord, putPocket: PutRecord = succeed) => {
	vi.resetModules();
	const writes: Written[] = [];
	const pocketWrites: Written[] = [];
	const attempts = { count: 0 };
	vi.doMock("#lib/api/write.ts", () => ({
		putRecord: vi.fn(
			async (_agent: unknown, _collection: unknown, rkey: string, record: unknown) => {
				try {
					await putRecord(rkey, record);
					writes.push({ rkey, record: record as Record<string, unknown> });
				} finally {
					attempts.count += 1;
				}
			}
		)
	}));
	vi.doMock("#lib/api/pocket.ts", () => ({
		putPocketRecord: vi.fn(
			async (_ctx: unknown, _collection: unknown, rkey: string, record: unknown) => {
				await putPocket(rkey, record);
				pocketWrites.push({ rkey, record: record as Record<string, unknown> });
			}
		)
	}));
	vi.doMock("#lib/api/cache.ts", () => ({ clear: () => {} }));
	const attestation = await import("./attestation");
	attestation.attestToPocketAt("https://bobbin.test");
	const queued = async (count: number) => {
		await vi.waitFor(() => {
			expect(attestation.pendingAttestations(didOf(agent.sub)).length).toBe(count);
		});
	};
	return { attestation, writes, pocketWrites, attempts, queued };
};
const fail: PutRecord = async () => {
	throw new Error("The PDS is unreachable.");
};
const failFirst = (() => {
	let first = true;
	return async (...args: Parameters<PutRecord>) => {
		if (first) {
			first = false;
			return fail(...args);
		}
		return succeed(...args);
	};
})();

beforeEach(() => {
	store.clear();
	vi.stubGlobal("localStorage", fakeStorage);
});

afterEach(() => {
	vi.unstubAllGlobals();
});

describe("attest and flushAttestations", () => {
	it("queues one subject once, retries with its minted rkey, and never requeues settled subjects", async () => {
		const { attestation, writes, attempts, queued } = await loadWith(failFirst);
		attestation.attest(agent, subject);
		await vi.waitFor(() => expect(attempts.count).toBe(1));
		attestation.attest(agent, subject);
		expect(attestation.pendingAttestations(didOf(agent.sub)).length).toBe(1);
		const failures = await attestation.flushAttestations(agent);
		expect(failures).toEqual([]);
		await queued(0);
		expect(writes).toHaveLength(1);
		attestation.attest(agent, subject);
		await queued(0);
		expect(writes).toHaveLength(1);
		expect([...store.keys()].filter((key) => key.startsWith(settledPrefix))).toHaveLength(1);
	});

	it("attests a repeated cid under a new change, and still dedupes the same change and unresolved replays", async () => {
		const first = gitOidOf("1".repeat(40));
		const reopened = gitOidOf("2".repeat(40));
		const changes = [first, reopened, reopened];
		vi.stubGlobal(
			"fetch",
			vi.fn(async () => {
				const changeId = changes.shift();
				return {
					ok: true,
					json: async () => ({ versions: [{ cid: subject.cid, changeId }] })
				} as unknown as Response;
			})
		);
		const { attestation, writes, queued } = await loadWith(succeed);

		for (let count = 0; count < 3; count += 1) {
			attestation.attest(agent, subject, knotOf("knot.test"));
			await queued(0);
		}
		expect(writes.map((write) => write.record.change)).toEqual([first, reopened]);

		attestation.attest(agent, other);
		await queued(0);
		attestation.attest(agent, other);
		await queued(0);
		expect(writes).toHaveLength(3);
	});

	it("reports each failure message, keeps failed entries queued, and survives corrupt rows and full quotas", async () => {
		store.set("tangled:attestations:did:plc:writer:3lacorrupt", "{not json");
		const { attestation, queued } = await loadWith(fail);
		attestation.attest(agent, subject);
		await queued(1);
		const failures = await attestation.flushAttestations(agent);
		expect(failures[0]).toBe("The PDS is unreachable.");
		expect(attestation.pendingAttestations(didOf(agent.sub)).length).toBe(1);

		vi.stubGlobal("localStorage", {
			...fakeStorage,
			setItem: () => {
				throw new DOMException("Local storage is full.", "QuotaExceededError");
			}
		});
		expect(() => attestation.attest(agent, subject)).not.toThrow();
	});

	it("only reports entries as failed once a write for them has failed", async () => {
		let go: (() => void) | undefined;
		const until = new Promise<void>((resolve) => {
			go = resolve;
		});
		const { attestation, attempts, queued } = await loadWith(async () => {
			await until;
			return fail();
		});
		const did = didOf(agent.sub);
		attestation.attest(agent, subject);
		await queued(1);
		expect(attestation.failedAttestations(did)).toHaveLength(0);
		go?.();
		await vi.waitFor(() => expect(attempts.count).toBe(1));
		await vi.waitFor(() => expect(attestation.failedAttestations(did)).toHaveLength(1));
		expect(attestation.pendingAttestations(did)[0]?.rkey).toBe(
			attestation.failedAttestations(did)[0]?.rkey
		);
	});

	it("takes the newest change listRecordVersions has for a cid, and writes without one when the listing fails", async () => {
		const pages = [
			{ versions: [{ cid: other.cid, changeId: "3".repeat(40) }], cursor: "500" },
			{
				versions: [
					{ cid: subject.cid, changeId: "5d1f0a3c9b8e47d2a1c6f4e8b3d7a2c5e9f1b6d8" },
					{ cid: subject.cid, changeId: "1c0ffee1c0ffee1c0ffee1c0ffee1c0ffee1c0ff" }
				]
			}
		];
		const asked: string[] = [];
		const orders: (string | null)[] = [];
		const limits: (string | null)[] = [];
		vi.stubGlobal(
			"fetch",
			vi.fn(async (input: URL) => {
				if (String(input).includes("knot.other"))
					return { ok: false } as unknown as Response;
				asked.push(`${new URL(String(input)).searchParams.get("cursor")}`);
				orders.push(new URL(String(input)).searchParams.get("order"));
				limits.push(new URL(String(input)).searchParams.get("limit"));
				return {
					ok: true,
					json: async () => pages[asked.length - 1]
				} as unknown as Response;
			})
		);
		const { attestation, writes, queued } = await loadWith(succeed);
		attestation.attest(agent, subject, knotOf("knot.test"));
		await queued(0);
		attestation.attest(agent, other, knotOf("knot.other"));
		await queued(0);
		expect(writes[0]?.record.change).toBe("5d1f0a3c9b8e47d2a1c6f4e8b3d7a2c5e9f1b6d8");
		expect(writes[1]?.record.change).toBeUndefined();
		expect(asked).toEqual(["0", "500"]);
		expect(orders).toEqual(["desc", "desc"]);
		expect(limits).toEqual(["500", "500"]);
	});

	it("writes no change when the walk ends before a match", async () => {
		const answers = [
			{ versions: [{ cid: other.cid, changeId: "1".repeat(40) }], cursor: "500" },
			undefined
		];
		vi.stubGlobal(
			"fetch",
			vi.fn(async () => {
				const answer = answers.shift();
				return {
					ok: answer !== undefined,
					json: async () => answer
				} as unknown as Response;
			})
		);
		const { attestation, writes, queued } = await loadWith(succeed);

		attestation.attest(agent, subject, knotOf("knot.test"));
		await queued(0);

		expect(writes[0]?.record.change).toBeUndefined();
	});

	it("doesn't write again for a replay whose change can't be looked up", async () => {
		const answers = [{ versions: [{ cid: subject.cid, changeId: "1".repeat(40) }] }, undefined];
		vi.stubGlobal(
			"fetch",
			vi.fn(async () => {
				const answer = answers.shift();
				return {
					ok: answer !== undefined,
					json: async () => answer
				} as unknown as Response;
			})
		);
		const { attestation, writes, queued } = await loadWith(succeed);

		attestation.attest(agent, subject, knotOf("knot.test"));
		await queued(0);
		attestation.attest(agent, subject, knotOf("knot.test"));
		await queued(0);

		expect(writes).toHaveLength(1);
	});

	it("drops an entry queued before it recorded that the repo is public", async () => {
		const rkey = now();
		store.set(
			`tangled:attestations:did:plc:writer:${rkey}`,
			JSON.stringify({ rkey, subject, createdAt: new Date().toISOString() })
		);
		const { attestation, attempts, queued } = await loadWith(succeed);

		await attestation.flushAttestations(agent);
		await queued(0);

		expect(attempts.count).toBe(0);
	});

	describe("for a private repo", () => {
		it("saves the attestation to pocket, not the pds", async () => {
			const { attestation, writes, pocketWrites, queued } = await loadWith(succeed);

			attestation.attest(agent, subject, knotOf("knot.test"), true);
			await queued(0);

			expect(writes).toEqual([]);
			expect(pocketWrites).toHaveLength(1);
			expect(pocketWrites[0].record).toMatchObject({
				$type: "org.tangled.graph.attestation",
				subject: { uri: subject.uri, cid: subject.cid }
			});
			expect([...store.keys()].filter((key) => key.startsWith(settledPrefix))).toHaveLength(
				1
			);
		});

		it("doesn't ask the knot for the change", async () => {
			const asked = vi.fn(async () => ({ ok: false }) as unknown as Response);
			vi.stubGlobal("fetch", asked);
			const { attestation, pocketWrites, queued } = await loadWith(succeed);

			attestation.attest(agent, subject, knotOf("knot.test"), true);
			await queued(0);

			expect(asked).not.toHaveBeenCalled();
			expect(pocketWrites[0].record).not.toHaveProperty("change");
		});

		it("keeps it queued and reports the failure when pocket refuses", async () => {
			const { attestation, writes, queued } = await loadWith(succeed, async () => {
				throw new Error("pocket is down");
			});
			attestation.attest(agent, subject, undefined, true);
			await queued(1);

			const failures = await attestation.flushAttestations(agent);

			expect(failures).toEqual(["pocket is down"]);
			expect(attestation.failedAttestations(didOf(agent.sub))).toHaveLength(1);
			expect(writes).toEqual([]);
		});
	});
	it("dismissal mid-flush drops queued entries and lets in-flight writes finish", async () => {
		let go: (() => void) | undefined;
		const until = new Promise<void>((resolve) => {
			go = resolve;
		});
		let dispatched = 0;
		const { attestation, writes, queued } = await loadWith(async () => {
			dispatched += 1;
			if (dispatched === 1) await until;
			return succeed();
		});
		attestation.attest(agent, subject);
		await vi.waitFor(() => expect(dispatched).toBe(1));
		attestation.attest(agent, other);
		await queued(2);
		attestation.dismissAttestations(didOf(agent.sub));
		go?.();
		await queued(0);
		await vi.waitFor(() => expect(writes).toHaveLength(1));
	});
});

describe("attestationPermissions", () => {
	const entry = (flag: "public" | "private") =>
		({
			rkey: now(),
			subject,
			createdAt: "2026-11-19T00:00:00.000Z",
			[flag]: true
		}) as unknown as PendingAttestation;

	it("wants the repo grant for a public repo's entry and the pocket one for a private repo's", async () => {
		const { attestation } = await loadWith(succeed);

		expect(attestation.attestationPermissions([entry("public")])).toEqual([
			{
				resource: "repo",
				collection: attestation.ATTESTATION_COLLECTION,
				actions: ["create", "update"]
			}
		]);
		expect(attestation.attestationPermissions([entry("private")])).toEqual([
			{
				resource: "rpc",
				lxm: "com.bad-example.pocket.putRecord",
				aud: "did:web:tangled.org#tangled_pocket"
			}
		]);
		expect(
			attestation.attestationPermissions([entry("public"), entry("private")])
		).toHaveLength(2);
	});
});
