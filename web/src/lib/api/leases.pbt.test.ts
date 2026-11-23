import fc from "fast-check";
import { fileURLToPath } from "node:url";
import { afterEach, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import metadata from "#lib/oauth-client-metadata.ts";
import * as leases from "#lib/api/leases.ts";
import { knobs, regressions, swarm } from "#lib/testing/pbt.ts";

type Edit = { add: string[]; remove: string[] };

// leases.ts loads once and saves into whichever run is current, because reloading
// it per run was most of the test's time
const current = vi.hoisted(() => ({
	edit: (_changes: Edit): Promise<string[]> => Promise.resolve([])
}));
vi.mock("$app/env", () => ({ browser: true }));
vi.mock("#lib/api/preferences.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/preferences.ts")>()),
	editPrivateKnots: (_ctx: unknown, changes: Edit) => current.edit(changes)
}));

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const T0 = Date.parse("2026-11-18T12:00:00Z");
const LIST = "org.tangled.space.listSpaces";
const ALICE = "did:plc:alice";
const KEPT = "tangled.leases." + ALICE;
const KNOTS = ["one.test", "two.test"] as const;
const REPOS = ["did:plc:r1", "did:plc:r2", "did:plc:r3"] as const;

type Knot = (typeof KNOTS)[number];
type Repo = (typeof REPOS)[number];

const keyOf = (knot: string, repo: string) => `${knot}|${repo}`;

// the stubs and the model keep separate copies, so the model never reads back what the
// keeper touched
interface World {
	spaces: Record<Knot, Repo[]>;
	lease: Record<string, number>;
	refused: string[];
	down: Knot[];
	granted: boolean;
	prefs: string[];
}

const freshWorld = (): World => ({
	spaces: { "one.test": ["did:plc:r1"], "two.test": [] },
	lease: {},
	refused: [],
	down: [],
	granted: true,
	prefs: []
});

interface Env {
	agent: OAuthUserAgent;
	world: World;
	storage: Map<string, string>;
	writes: string[];
	calls: string[];
	edits: Edit[];
	settle: () => Promise<void>;
	flush: () => Promise<void>;
}

// don't await keeper calls in commands because scheduled replies block until settle runs
const setup = (s: fc.Scheduler): Env => {
	vi.useFakeTimers();
	// a failed run can leave the keeper's timer pending, and it would write into this run
	vi.clearAllTimers();
	vi.setSystemTime(T0);
	const world = freshWorld();
	const storage = new Map<string, string>();
	const writes: string[] = [];
	const calls: string[] = [];
	const edits: Env["edits"] = [];
	const agent = {
		sub: ALICE,
		session: { token: { scope: metadata.scope } },
		handle: async () => Response.json({ token: "service-auth" })
	} as unknown as OAuthUserAgent;
	const answer = (call: string, response: Response) => {
		calls.push(`${Date.now()} ${call}`);
		return s.schedule(Promise.resolve(response), call);
	};
	vi.stubGlobal(
		"fetch",
		vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const url = new URL(String(input));
			const knot = url.host as Knot;
			const down = () => Response.json({ error: "Down" }, { status: 502 });
			if (url.pathname.endsWith(LIST))
				return answer(
					`list ${knot}`,
					world.down.includes(knot)
						? down()
						: Response.json({ spaces: world.spaces[knot].map((uri) => ({ uri })) })
				);
			const repo = (JSON.parse(String(init?.body)) as { repo: string }).repo;
			const key = keyOf(knot, repo);
			const lease = world.lease[key];
			return answer(
				`refresh ${knot} ${repo}`,
				world.down.includes(knot)
					? down()
					: world.refused.includes(key)
						? Response.json({ error: "RepoNotFound" }, { status: 404 })
						: Response.json({
								leases:
									lease === undefined
										? []
										: [
												{
													indexer: "did:web:mirror.test",
													expiresAt: new Date(lease).toISOString()
												}
											]
							})
			);
		})
	);
	vi.stubGlobal("localStorage", {
		getItem: (key: string) => storage.get(key) ?? null,
		setItem: (key: string, value: string) => {
			storage.set(key, value);
			writes.push(key);
		}
	});
	current.edit = (changes) => {
		edits.push(changes);
		world.prefs = [
			...world.prefs.filter((knot) => !changes.remove.includes(knot)),
			...changes.add.filter((knot) => !world.prefs.includes(knot))
		];
		return s.schedule(Promise.resolve([...world.prefs]), "edit");
	};
	const flush = async () => {
		for (let i = 0; i < 30; i++) await Promise.resolve();
	};
	const settle = async () => {
		await flush();
		for (let rounds = 0; s.count() > 0; rounds++) {
			if (rounds === 50) throw new Error("the keeper never went quiet");
			await s.waitIdle();
			await flush();
		}
	};
	return { agent, world, storage, writes, calls, edits, settle, flush };
};

interface HeldRepo {
	knot: string;
	due: number;
}

interface Pass {
	knots: Map<string, number>;
	repos: Map<string, HeldRepo>;
	prefs?: string[];
	done: boolean;
}

class Model {
	clock = T0;
	world = freshWorld();
	stored?: { knots: Map<string, number>; repos: Map<string, HeldRepo> };
	asked?: { knots: Knot[]; keep: Knot[] };
	timer?: number;
	// only the newest pass counts, a newer one starts over and drops its answers
	newest?: Pass;
	calls: string[] = [];

	// a refresh is due at half a lease, the knot ignores one within the hour, and a knot
	// that allows no indexer is asked again in a day
	dueAfter(at: number, expiresAt?: number): number {
		return expiresAt === undefined ? at + DAY : at + Math.max((expiresAt - at) / 2, HOUR);
	}

	start(): void {
		const at = this.clock;
		const knots = new Map(this.stored?.knots);
		const repos = new Map(this.stored?.repos);
		for (const knot of [...(this.asked?.knots ?? []), ...(this.asked ? this.world.prefs : [])])
			if (!knots.has(knot)) knots.set(knot, 0);
		const calls: string[] = [];
		if (this.world.granted) {
			for (const [knot, listedAt] of knots) {
				if (at - listedAt < HOUR) continue;
				calls.push(`${at} list ${knot}`);
				if (this.world.down.includes(knot as Knot)) continue;
				const spaces: string[] = this.world.spaces[knot as Knot];
				for (const [repo, held] of repos)
					if (held.knot === knot && !spaces.includes(repo)) repos.delete(repo);
				for (const repo of spaces) if (!repos.has(repo)) repos.set(repo, { knot, due: 0 });
				knots.set(knot, at);
			}
			for (const [repo, held] of repos) {
				if (held.due > at) continue;
				const key = keyOf(held.knot, repo);
				calls.push(`${at} refresh ${held.knot} ${repo}`);
				if (this.world.down.includes(held.knot as Knot)) continue;
				if (this.world.refused.includes(key)) repos.delete(repo);
				else
					repos.set(repo, {
						knot: held.knot,
						due: this.dueAfter(at, this.world.lease[key])
					});
			}
		}
		let prefs: string[] | undefined;
		if (this.asked) {
			const { keep } = this.asked;
			const holding = [...new Set([...repos.values()].map((held) => held.knot))];
			const add = holding.filter((knot) => !this.world.prefs.includes(knot));
			const remove = this.world.prefs.filter(
				(knot) =>
					knots.get(knot) === at &&
					!holding.includes(knot) &&
					!keep.includes(knot as Knot)
			);
			if (add.length > 0 || remove.length > 0)
				prefs = [...this.world.prefs.filter((knot) => !remove.includes(knot)), ...add];
		}
		this.calls.push(...calls);
		this.timer = undefined;
		this.newest = { knots, repos, prefs, done: false };
		if (calls.length === 0) this.finish(this.newest);
	}

	finish(pass: Pass): void {
		if (pass.done) return;
		pass.done = true;
		this.stored = { knots: pass.knots, repos: pass.repos };
		if (pass.prefs) this.world.prefs = pass.prefs;
	}

	// the keeper looks again when the next repo is due, but not within an hour or past a day
	settle(): void {
		if (!this.newest) return;
		this.finish(this.newest);
		const due = Math.min(...[...this.newest.repos.values()].map((held) => held.due));
		this.timer = this.clock + Math.min(Math.max(due - this.clock, HOUR), DAY);
		this.newest = undefined;
	}

	open(repo: Repo, knot: Knot): void {
		if (this.stored?.repos.has(repo)) return;
		const knots = new Map(this.stored?.knots);
		if (!knots.has(knot)) knots.set(knot, 0);
		this.stored = { knots, repos: new Map(this.stored?.repos).set(repo, { knot, due: 0 }) };
		this.start();
	}
}

const stored = ({ storage }: Env) => {
	const raw = storage.get(KEPT);
	if (raw === undefined) return undefined;
	const held = JSON.parse(raw) as {
		knots: Record<string, number>;
		repos: Record<string, { knot: string }>;
	};
	return {
		knots: held.knots,
		repos: Object.fromEntries(Object.entries(held.repos).map(([did, { knot }]) => [did, knot]))
	};
};

const sorted = (xs: string[]) => [...xs].sort();

// every pass that started made its calls, but only the newest stored, edited the
// pocket and set the timer
const settled = async (m: Model, env: Env, label: string) => {
	await env.settle();
	m.settle();
	expect(stored(env), `${label}: stored`).toEqual(
		m.stored && {
			knots: Object.fromEntries(m.stored.knots),
			repos: Object.fromEntries([...m.stored.repos].map(([did, { knot }]) => [did, knot]))
		}
	);
	expect(sorted(env.calls), `${label}: knot calls`).toEqual(sorted(m.calls));
	expect(sorted(env.world.prefs), `${label}: private knots`).toEqual(sorted(m.world.prefs));
	expect(
		env.edits.filter(({ add, remove }) => add.length + remove.length === 0),
		`${label}: empty edits`
	).toEqual([]);
	expect(vi.getTimerCount(), `${label}: timers`).toBe(m.timer === undefined ? 0 : 1);
};

type Command = fc.AsyncCommand<Model, Env>;

const command = (name: string, run: (m: Model, env: Env) => Promise<void>): Command => ({
	check: () => true,
	run,
	toString: () => name
});

const fireTimer = async (m: Model, label: string) => {
	await vi.advanceTimersToNextTimerAsync();
	expect(Date.now(), `${label}: timer`).toBe(m.timer);
	m.clock = Date.now();
	m.start();
};

const advance = (ms: number) =>
	command(`advance(${ms / 60_000}m)`, async (m, env) => {
		await settled(m, env, `before advance(${ms / 60_000}m)`);
		const target = m.clock + ms;
		while (m.timer !== undefined && m.timer <= target) {
			await fireTimer(m, `advance(${ms / 60_000}m)`);
			await settled(m, env, `pass at +${(m.clock - T0) / 60_000}m`);
		}
		await vi.advanceTimersByTimeAsync(target - m.clock);
		m.clock = target;
		await settled(m, env, `after advance(${ms / 60_000}m)`);
	});

const fire = command("fire", async (m, env) => {
	await settled(m, env, "before fire");
	if (m.timer === undefined) return;
	await fireTimer(m, "fire");
	await env.flush();
});

const open = (repo: Repo, knot: Knot) =>
	command(`open(${repo.slice(8)}@${knot})`, async (m, env) => {
		leases.keepLeaseOn(env.agent, { repoDid: repo, knot, private: true });
		m.open(repo, knot);
		await env.flush();
	});

const keep = (knots: Knot[], saved: Knot[]) =>
	command(`keep(${knots};saved ${saved})`, async (m, env) => {
		env.world.prefs = [...saved];
		m.world.prefs = [...saved];
		void leases.keepLeases(env.agent, knots, {
			ctx: {} as never,
			stored: [...saved],
			keep: knots
		});
		m.asked = { knots, keep: knots };
		m.start();
		await env.flush();
	});

const settle = command("settle", (m, env) => settled(m, env, "settle"));

// settle first because Model reads world once when a pass starts
// the world changes once what's in flight has answered, so a pass sees one world
const change = (name: string, apply: (world: World, m: Model, env: Env) => void) =>
	command(name, async (m, env) => {
		await settled(m, env, `before ${name}`);
		apply(env.world, m, env);
		apply(m.world, m, env);
	});

const ops = () => [
	{
		arbitrary: fc
			.constantFrom(5 * 60_000, 15 * 60_000, 30 * 60_000, HOUR, 2 * HOUR, 6 * HOUR, DAY)
			.map(advance),
		weight: 5
	},
	{ arbitrary: fc.constant(fire), weight: 3 },
	{ arbitrary: fc.constant(settle), weight: 2 },
	{
		arbitrary: fc
			.tuple(fc.constantFrom(...REPOS), fc.constantFrom(...KNOTS))
			.map(([repo, knot]) => open(repo, knot)),
		weight: 4
	},
	{
		arbitrary: fc
			.tuple(
				fc.uniqueArray(fc.constantFrom(...KNOTS), { maxLength: 2 }),
				fc.uniqueArray(fc.constantFrom(...KNOTS), { maxLength: 2 })
			)
			.map(([knots, saved]) => keep(knots, saved)),
		weight: 5
	},
	{
		arbitrary: fc
			.tuple(fc.constantFrom(...KNOTS), fc.subarray([...REPOS]))
			.map(([knot, spaces]) =>
				change(`spaces(${knot}: ${spaces.map((r) => r.slice(8))})`, (world) => {
					world.spaces[knot] = spaces;
				})
			),
		weight: 2
	},
	{
		arbitrary: fc
			.tuple(
				fc.constantFrom(...KNOTS),
				fc.constantFrom(...REPOS),
				fc.constantFrom<number | "none" | "refused">(
					HOUR,
					90 * 60_000,
					2 * HOUR,
					DAY,
					3 * DAY,
					"none",
					"refused"
				)
			)
			.map(([knot, repo, lease]) =>
				change(`lease(${repo.slice(8)}@${knot}: ${lease})`, (world, m) => {
					const key = keyOf(knot, repo);
					world.refused = world.refused.filter((k) => k !== key);
					delete world.lease[key];
					if (lease === "refused") world.refused.push(key);
					else if (lease !== "none") world.lease[key] = m.clock + lease;
				})
			),
		weight: 3
	},
	{
		arbitrary: fc.tuple(fc.constantFrom(...KNOTS), fc.boolean()).map(([knot, down]) =>
			change(`down(${knot}: ${down})`, (world) => {
				world.down = world.down.filter((k) => k !== knot).concat(down ? [knot] : []);
			})
		),
		weight: 2
	},
	{
		arbitrary: fc.boolean().map((granted) =>
			change(`grant(${granted})`, (world, _m, env) => {
				world.granted = granted;
				env.agent.session.token.scope = granted
					? metadata.scope
					: "atproto repo:org.tangled.feed.star";
			})
		)
	}
];

const withEnv = async (s: fc.Scheduler, run: (env: Env) => Promise<void>) => {
	const env = setup(s);
	try {
		await run(env);
	} finally {
		// drain edits before stopLeases because module-level saving carries across runs
		await env.settle().catch(() => {});
		leases.stopLeases();
	}
};

const runModel = (s: fc.Scheduler, commands: Iterable<Command>) =>
	withEnv(s, async (env) => {
		const m = new Model();
		await fc.asyncModelRun(() => ({ model: m, real: env }), commands);
		await settled(m, env, "at the end");
	});

const reply = async (s: fc.Scheduler, env: Env, count = 1) => {
	await env.flush();
	if (count > 0) {
		await s.waitNext(count);
		await env.flush();
	}
};

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

it(
	"holds leases across opens, keeps, timers and batches of knot answers",
	{ timeout: 5_000 + knobs().numRuns * 100 },
	async () => {
		await regressions(fileURLToPath(new URL("leases.pbt.regressions", import.meta.url))).run(
			fc.asyncProperty(
				fc.scheduler(),
				swarm(ops(), { maxCommands: 30, size: "medium" }),
				runModel
			)
		);
	}
);

it("waits an hour after a refresh before asking again, even when a keep comes early", async () => {
	const [s] = fc.sample(fc.scheduler(), { numRuns: 1, seed: 1 });
	await runModel(s, [
		change("lease", (world, m) => {
			world.lease[keyOf("one.test", "did:plc:r1")] = m.clock + 90 * 60_000;
		}),
		open("did:plc:r1", "one.test"),
		settle,
		advance(50 * 60_000),
		keep([], []),
		settle
	]);
});

const overlap = async (s: fc.Scheduler, env: Env, released: number) => {
	void leases.keepLeases(env.agent, [...KNOTS]);
	await reply(s, env, released);
	const oldCalls = [
		`${T0} list one.test`,
		`${T0} list two.test`,
		`${T0} refresh one.test did:plc:r1`
	];
	expect(env.calls).toEqual(oldCalls.slice(0, released + 1));
	expect(s.count(), "one old reply stays parked at the switch").toBe(1);
	expect(stored(env)).toBeUndefined();

	env.world.spaces["one.test"] = ["did:plc:r3"];
	const newest = leases.keepLeases(env.agent, [...KNOTS]);
	await env.flush();
	expect(s.count(), "both passes have a pending reply").toBe(2);
	return { newest };
};

const latest = {
	knots: { "one.test": T0, "two.test": T0 },
	repos: { "did:plc:r3": "one.test" }
};

// these schedules put a newer pass ahead of an older reply instead of draining all replies
it.each([
	{ pending: "second listing", released: 1, order: [1, 3, 4, 5, 2, 6] },
	{ pending: "refresh", released: 2, order: [1, 2, 4, 5, 6, 3] }
])("keeps the newer pass while the old $pending is pending", ({ released, order }) => {
	const s = fc.schedulerFor(order);
	return withEnv(s, async (env) => {
		const { newest } = await overlap(s, env, released);
		await reply(s, env, 3);
		expect(s.count(), "older reply is still pending after the new pass").toBe(1);
		expect(stored(env), "newer pass stored its own listing").toEqual(latest);
		await newest;

		await env.settle();
		expect(stored(env), "older reply could not replace the newer repo").toEqual(latest);
		expect(vi.getTimerCount(), "older reply could not arm another timer").toBe(1);
	});
});

it("queues a new Pocket edit even when the newer refresh beats the removal reply", () => {
	const s = fc.schedulerFor([1, 3, 2, 4]);
	return withEnv(s, async (env) => {
		const knot = "one.test";
		const repoDid = "did:plc:r1";
		const remove = { add: [], remove: [knot] };
		env.world.spaces[knot] = [];
		env.world.prefs = [knot];
		void leases.keepLeases(env.agent, [], { ctx: {} as never, stored: [knot], keep: [] });
		await reply(s, env);
		expect(env.edits).toEqual([remove]);
		expect(s.count()).toBe(1);

		leases.keepLeaseOn(env.agent, { repoDid, knot, private: true });
		await reply(s, env);
		expect(env.calls.at(-1)).toBe(`${T0} refresh ${knot} ${repoDid}`);
		expect(s.count(), "old Pocket reply is still pending").toBe(1);
		expect(env.edits).toEqual([remove]);

		await env.settle();
		expect(env.edits, "refresh must re-add the knot after the removal reply").toEqual([
			remove,
			{ add: [knot], remove: [] }
		]);
		expect(env.world.prefs).toEqual([knot]);
		expect(vi.getTimerCount(), "only the newer pass armed a timer").toBe(1);
	});
});

const raceKeepers = (s: fc.Scheduler, released: number) =>
	withEnv(s, async (env) => {
		await overlap(s, env, released);

		await env.settle();
		expect(env.writes, "only the newer pass can store, regardless of completion order").toEqual(
			[KEPT]
		);
		expect(stored(env)).toEqual(latest);
		expect(vi.getTimerCount()).toBe(1);
	});

it(
	"stores only the latest pass across overlapping listing and refresh replies",
	{ timeout: 5_000 + knobs().numRuns * 100 },
	async () => {
		await regressions(fileURLToPath(new URL("leases.race.regressions", import.meta.url))).run(
			fc.asyncProperty(fc.scheduler(), fc.integer({ min: 0, max: 2 }), raceKeepers)
		);
	}
);
