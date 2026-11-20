import fc from "fast-check";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expectProp, knobs, regressions, swarm, type Saved } from "#lib/testing/pbt.ts";

// planted bug: re-holding an id keeps its old at
const TTL = 100;
class Keeper {
	leases = new Map<string, { at: number; expiresAt: number }>();
	now = 0;
	hold(id: string) {
		const at = this.leases.get(id)?.at ?? this.now;
		this.leases.set(id, { at, expiresAt: at + TTL });
	}
	drop(id: string) {
		this.leases.delete(id);
	}
	tick(ms: number) {
		this.now += ms;
	}
}

interface Model {
	held: Map<string, number>;
	now: number;
}

class Hold implements fc.Command<Model, Keeper> {
	constructor(readonly id: string) {}
	check = () => true;
	run(m: Model, r: Keeper) {
		m.held.set(this.id, m.now);
		r.hold(this.id);
	}
	toString = () => `hold(${this.id})`;
}

class Drop implements fc.Command<Model, Keeper> {
	constructor(readonly id: string) {}
	check = () => true;
	run(m: Model, r: Keeper) {
		m.held.delete(this.id);
		r.drop(this.id);
	}
	toString = () => `drop(${this.id})`;
}

class Tick implements fc.Command<Model, Keeper> {
	constructor(readonly ms: number) {}
	check = () => true;
	run(m: Model, r: Keeper) {
		m.now += this.ms;
		r.tick(this.ms);
	}
	toString = () => `tick(${this.ms})`;
}

class Check implements fc.Command<Model, Keeper> {
	constructor(readonly id: string) {}
	check = () => true;
	run(m: Model, r: Keeper) {
		const want = m.held.has(this.id) ? m.held.get(this.id)! + TTL : undefined;
		expect(r.leases.get(this.id)?.expiresAt, `${this.id} want ${want}`).toBe(want);
	}
	toString = () => `check(${this.id})`;
}

const id = fc.constantFrom("a", "b", "c");

const keeperOps = () => [
	{ arbitrary: id.map((i) => new Hold(i)), weight: 3 },
	{ arbitrary: id.map((i) => new Drop(i)) },
	{ arbitrary: fc.integer({ min: 0, max: 99 }).map((ms) => new Tick(ms)) },
	{ arbitrary: id.map((i) => new Check(i)), weight: 4 }
];

const keeperProp = () =>
	fc.property(swarm(keeperOps()), (cs: Iterable<fc.Command<Model, Keeper>>) => {
		fc.modelRun(
			() => ({ model: { held: new Map<string, number>(), now: 0 }, real: new Keeper() }),
			cs
		);
	});

describe("knobs", () => {
	it("defaults to proptest's defaults", () => {
		expect(knobs({})).toEqual({ numRuns: 100, seed: undefined, verbose: false, persist: true });
	});

	it("reads proptest's names", () => {
		expect(
			knobs({
				PROPTEST_CASES: "7",
				PROPTEST_RNG_SEED: "42",
				PROPTEST_VERBOSE: "1",
				PROPTEST_DISABLE_FAILURE_PERSISTENCE: "1"
			})
		).toEqual({ numRuns: 7, seed: 42, verbose: true, persist: false });
	});
});

describe("expectProp", () => {
	it("asserts, so a property counts as having asserted", () => {
		expect(() => expectProp(true, "fine")).not.toThrow();
		expect(() => expectProp(false, "broken")).toThrow("broken");
	});
});

describe("swarm", () => {
	afterEach(() => vi.restoreAllMocks());

	it("can enable every op, and keeps the command cap", () => {
		const traces = fc.sample(swarm(keeperOps(), { maxCommands: 5 }), { numRuns: 30, seed: 1 });
		const seen = new Set(
			traces.flatMap((cs) => [...cs].map((c) => c.toString().split("(")[0]))
		);
		expect(seen).toEqual(new Set(["hold", "drop", "tick", "check"]));
		expect(traces.every((cs) => [...cs].length <= 5)).toBe(true);
	});

	it("never runs an op whose mask came up disabled", () => {
		const traces = fc.sample(
			swarm([{ arbitrary: fc.constant(new Hold("a")), weight: 0 }, keeperOps()[1]]),
			{ numRuns: 30, seed: 2 }
		);
		expect(traces.flatMap((cs) => [...cs].map((c) => c.toString()))).not.toContain("hold(a)");
	});

	it("leaves empty traces when nothing is enabled", () => {
		const traces = fc.sample(swarm([{ arbitrary: fc.constant(new Hold("a")), weight: 0 }]), {
			numRuns: 10,
			seed: 3
		});
		expect(traces.every((cs) => [...cs].length === 0)).toBe(true);
	});
});

describe("regressions", () => {
	let dir: string;
	beforeEach(() => {
		dir = mkdtempSync(join(tmpdir(), "pbt-"));
	});
	afterEach(() => {
		rmSync(dir, { recursive: true, force: true });
	});

	const caseOf = (saved: Saved) => Number(saved.path?.split(":")[0]);
	const sumBelow20 = fc.property(fc.array(fc.integer({ min: 0, max: 9 })), (xs) => {
		expect(xs.reduce((a, b) => a + b, 0)).toBeLessThan(20);
	});

	it("writes nothing when the property holds", async () => {
		const file = join(dir, "clean.txt");
		await regressions(file).run(
			fc.property(fc.integer(), (n) => {
				expect(typeof n).toBe("number");
			}),
			{ numRuns: 10 }
		);
		expect(existsSync(file)).toBe(false);
	});

	it("replays a saved commands failure first, with fewer runs than it took to find", async () => {
		const file = join(dir, "keeper.txt");
		const reg = regressions(file);
		await expect(reg.run(keeperProp(), { numRuns: 100, seed: 6 })).rejects.toThrow();
		const [saved] = reg.saved();
		expect(caseOf(saved)).toBeGreaterThan(0);
		expect(JSON.parse(readFileSync(file, "utf8").trim()).note).toBe(saved.note);
		await expect(reg.run(keeperProp(), { numRuns: 1, seed: 8 })).rejects.toThrow(
			`seed: ${saved.seed},`
		);
	});

	it("replays a saved plain failure first, with fewer runs than it took to find", async () => {
		const file = join(dir, "plain.txt");
		const reg = regressions(file);
		await expect(reg.run(sumBelow20, { numRuns: 100, seed: 6 })).rejects.toThrow();
		const [saved] = reg.saved();
		expect(caseOf(saved)).toBeGreaterThan(0);
		await expect(reg.run(sumBelow20, { numRuns: 1, seed: 8 })).rejects.toThrow(
			`seed: ${saved.seed},`
		);
	});

	it("takes its runs and seed from the knobs", async () => {
		const file = join(dir, "knobs.txt");
		const seen: number[] = [];
		const prop = fc.property(fc.integer(), (n) => {
			seen.push(n);
			expect(typeof n).toBe("number");
		});
		await regressions(file, knobs({ PROPTEST_CASES: "3", PROPTEST_RNG_SEED: "5" })).run(prop);
		const first = seen.splice(0);
		await regressions(file, knobs({ PROPTEST_CASES: "3", PROPTEST_RNG_SEED: "5" })).run(prop);
		expect(first).toHaveLength(3);
		expect(seen).toEqual(first);
	});

	it("neither replays nor saves with persistence disabled", async () => {
		const file = join(dir, "off.txt");
		const off = regressions(file, knobs({ PROPTEST_DISABLE_FAILURE_PERSISTENCE: "1" }));
		await expect(off.run(sumBelow20, { numRuns: 100, seed: 6 })).rejects.toThrow();
		expect(existsSync(file)).toBe(false);
		const on = regressions(file);
		await expect(on.run(sumBelow20, { numRuns: 100, seed: 6 })).rejects.toThrow();
		await expect(off.run(sumBelow20, { numRuns: 1, seed: 8 })).resolves.toBeUndefined();
	});
});
