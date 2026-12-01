import fc from "fast-check";
import { expect } from "vitest";

// proptest's env names, so the same knobs work in rust, go and here
export interface Knobs {
	numRuns: number;
	seed?: number;
	verbose: boolean;
	persist: boolean;
}

export const knobs = (env: Record<string, string | undefined> = process.env): Knobs => ({
	numRuns: Number(env.PROPTEST_CASES ?? "") || 100,
	seed: env.PROPTEST_RNG_SEED ? Number(env.PROPTEST_RNG_SEED) : undefined,
	verbose: env.PROPTEST_VERBOSE === "1",
	persist: env.PROPTEST_DISABLE_FAILURE_PERSISTENCE !== "1"
});

// properties can't just return a boolean because vitest sets requireAssertions
export const expectProp = (condition: boolean, label: string) =>
	expect(condition, label).toBe(true);

// enables a random subset of ops per case. weight sets enable odds, not pick rate
export function swarm<M extends object, R>(
	ops: fc.MaybeWeightedArbitrary<fc.AsyncCommand<M, R>>[],
	constraints?: fc.CommandsContraints
): fc.Arbitrary<Iterable<fc.AsyncCommand<M, R>>>;
export function swarm<M extends object, R>(
	ops: fc.MaybeWeightedArbitrary<fc.Command<M, R>>[],
	constraints?: fc.CommandsContraints
): fc.Arbitrary<Iterable<fc.Command<M, R>>>;
export function swarm<M extends object, R>(
	ops: fc.MaybeWeightedArbitrary<fc.Command<M, R>>[],
	constraints: fc.CommandsContraints = {}
): fc.Arbitrary<Iterable<fc.Command<M, R>>> {
	const plain = ops.map((op) => ("arbitrary" in op ? op.arbitrary : op));
	const masks = ops.map((op) =>
		fc.oneof(
			{ arbitrary: fc.constant(true), weight: "arbitrary" in op ? (op.weight ?? 1) : 1 },
			fc.constant(false)
		)
	);
	return fc.tuple(...masks).chain((enabled) => {
		const on = plain.filter((_, i) => enabled[i]);
		return on.length === 0
			? fc.constant<Iterable<fc.Command<M, R>>>([])
			: fc.commands(on, { maxCommands: 100, ...constraints });
	});
}

export interface Saved {
	seed: number;
	path?: string;
	// for reading only, a commands counterexample is live objects and can't be rebuilt
	note?: string;
}

// lazy node:fs because browser tests import this with persist: false
const load = (file: string): Saved[] => {
	const { existsSync, readFileSync } = process.getBuiltinModule("node:fs");
	return existsSync(file)
		? readFileSync(file, "utf8")
				.split("\n")
				.filter((line) => line.trim() && !line.startsWith("#"))
				.map((line) => JSON.parse(line) as Saved)
		: [];
};

// fc.assert with path skips rebuilding fc.commands and passes. replay from seed up to failedAt
const replay = async <Ts>(
	property: fc.IRawProperty<Ts>,
	saved: Saved,
	params: fc.Parameters<Ts>
) => {
	const failedAt = saved.path ? Number(saved.path.split(":")[0]) : NaN;
	await fc.assert(property, {
		...params,
		seed: saved.seed,
		numRuns: Number.isInteger(failedAt) ? failedAt + 1 : params.numRuns
	});
};

// like proptest-regressions: replays every saved failure first, then appends new ones,
// one json object per line
export const regressions = (file: string, { numRuns, seed, verbose, persist } = knobs()) => ({
	saved: (): Saved[] => load(file),

	async run<Ts>(property: fc.IRawProperty<Ts>, given: fc.Parameters<Ts> = {}): Promise<void> {
		const params = { numRuns, verbose, ...(seed === undefined ? {} : { seed }), ...given };
		if (persist) for (const saved of load(file)) await replay(property, saved, params);
		const details = await fc.check(property, params);
		if (!details.failed || details.interrupted) return;
		if (persist) {
			const { appendFileSync, mkdirSync } = process.getBuiltinModule("node:fs");
			const { dirname } = process.getBuiltinModule("node:path");
			mkdirSync(dirname(file), { recursive: true });
			appendFileSync(
				file,
				`${JSON.stringify({
					seed: details.seed,
					...(details.counterexamplePath ? { path: details.counterexamplePath } : {}),
					...(details.counterexample
						? { note: fc.stringify(details.counterexample) }
						: {})
				})}\n`
			);
		}
		throw new Error(fc.defaultReportMessage(details), { cause: details.errorInstance });
	}
});
