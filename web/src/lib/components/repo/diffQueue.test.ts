import { beforeEach, describe, expect, it, vi } from "vitest";
import { knotMirrorTarget } from "#lib/api/gitclient.ts";
import type { Fetch } from "#lib/fetch.ts";
import type { RepoDiff, RepoDiffDeps, RepoDiffFile } from "#lib/api/repoDiff.ts";
import { createDiffQueue, type DiffEntry } from "#lib/components/repo/diffQueue.ts";

const { fetchSides, parseDiffInWorker, streamPatchInWorker } = vi.hoisted(() => ({
	fetchSides: vi.fn(),
	parseDiffInWorker: vi.fn(),
	streamPatchInWorker: vi.fn()
}));

vi.mock("#lib/api/repoDiff.ts", () => ({ fetchSides }));
vi.mock("#lib/components/repo/diffRpc.ts", () => ({ parseDiffInWorker, streamPatchInWorker }));

// the real one fetches and parses in a worker, answering in batches; the mock
// just replays whatever batches a test hands it
const patchYielding = (...batches: { name: string; hunks: never[]; prevName?: string }[][]) =>
	streamPatchInWorker.mockImplementation(
		async (_url: string, onFiles: (files: unknown[]) => void) => {
			for (const batch of batches) onFiles(batch);
		}
	);

const base = (name: string) => ({
	key: `${name}\u2192${name}`,
	name,
	kind: "changed" as const,
	stat: { insertions: 1, deletions: 0 },
	lines: 4
});

const side = (name: string, oid: string) => ({
	path: name,
	oid,
	isBinary: false,
	isSubmodule: false,
	size: 12
});

const file = (name: string): RepoDiffFile => ({
	...base(name),
	sides: { lhs: side(name, "a"), rhs: side(name, "b") }
});

const noteFile = (name: string): RepoDiffFile => ({ ...base(name), note: "binary" });

const diffOf = (...files: RepoDiffFile[]): RepoDiff => ({
	files,
	stat: { insertions: 1, deletions: 0, files_changed: files.length },
	contents: { oldRef: "old", newRef: "new" }
});

const harness = (diff: RepoDiff, deps = {} as RepoDiffDeps) => {
	let entries: Record<string, DiffEntry> = {};
	let patchExpected = false;
	const queue = createDiffQueue({
		deps: () => deps,
		diff: () => diff,
		entry: (key) => entries[key],
		put: (parsed) => (entries = { ...entries, ...parsed }),
		patchExpected: () => patchExpected
	});
	return {
		queue,
		get entries() {
			return entries;
		},
		expectPatch: (expected: boolean) => (patchExpected = expected)
	};
};

const mirrorHarness = async (fetch: Fetch, ...files: RepoDiffFile[]) => {
	const actual =
		await vi.importActual<typeof import("#lib/api/repoDiff.ts")>("#lib/api/repoDiff.ts");
	fetchSides.mockImplementation(actual.fetchSides);
	const git = knotMirrorTarget(
		{ bobbinUrl: "https://bobbin.test" },
		{ repoDid: "did:plc:reef" },
		fetch
	);
	return harness(diffOf(...files), { ctx: git.ctx, git });
};

const deferred = <T>() => {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((r) => (resolve = r));
	return { promise, resolve };
};

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("createDiffQueue", () => {
	beforeEach(() => vi.clearAllMocks());

	it("leaves a wanted file to the patch while one is still expected", async () => {
		fetchSides.mockResolvedValue({ note: "should never be asked for" });
		const { queue, entries, expectPatch } = harness(diffOf(file("a.ts")));
		expectPatch(true);

		queue.want("a.ts\u2192a.ts");
		await settle();

		expect(fetchSides).not.toHaveBeenCalled();
		expect(entries).toEqual({});
	});

	it("fetches a prioritized file without waiting for the patch", async () => {
		fetchSides.mockResolvedValue({ note: "unreadable" });
		const run = harness(diffOf(file("a.ts"), file("b.ts")));
		run.expectPatch(true);

		run.queue.want("a.ts→a.ts");
		run.queue.prioritize("b.ts→b.ts");
		await settle();

		expect(fetchSides).toHaveBeenCalledTimes(1);
		expect(run.entries).toEqual({ "b.ts→b.ts": { note: "unreadable" } });
	});

	it("fetches what the patch never carried once it settles", async () => {
		fetchSides.mockResolvedValue({ note: "binary" });
		const held = harness(diffOf(file("a.ts")));
		held.expectPatch(true);
		held.queue.want("a.ts\u2192a.ts");
		await settle();

		held.expectPatch(false);
		held.queue.drain();
		await settle();

		expect(fetchSides).toHaveBeenCalledTimes(1);
		expect(held.entries["a.ts\u2192a.ts"]).toEqual({ note: "binary" });
	});

	it("parses a file's two sides and keeps the result", async () => {
		fetchSides.mockResolvedValue({
			oldFile: { name: "a.ts", contents: "old" },
			newFile: { name: "a.ts", contents: "new" }
		});
		parseDiffInWorker.mockResolvedValue({ name: "a.ts", hunks: [] });
		const a = file("a.ts");
		const h = harness(diffOf(a));

		h.queue.want(a.key);
		await settle();

		expect(h.entries[a.key]).toEqual({ name: "a.ts", hunks: [] });
		expect(parseDiffInWorker).toHaveBeenCalledOnce();
	});

	it("pauses pending reads on 429 and retries only the refused side", async () => {
		const reads: string[] = [];
		const fetch: Fetch = async (input) => {
			const url = new URL(String(input));
			if (!url.pathname.endsWith("getEntry")) return new Response("text");
			const key = `${url.searchParams.get("ref")}:${url.searchParams.get("path")}`;
			reads.push(key);
			return key === "new:a" && reads.filter((k) => k === key).length === 1
				? new Response(null, { status: 429, headers: { "retry-after": "3" } })
				: Response.json({ mode: "0100644", size: 4 });
		};
		const [a, b] = [file("a"), file("b")];
		const h = await mirrorHarness(fetch, a, b);
		vi.useFakeTimers();
		try {
			h.queue.want(a.key);
			await vi.advanceTimersByTimeAsync(500);
			h.queue.want(b.key);
			await vi.advanceTimersByTimeAsync(2499);
			expect(reads).toEqual(["old:a", "new:a"]);
			await vi.runAllTimersAsync();
			expect(reads.sort()).toEqual(["new:a", "new:a", "new:b", "old:a", "old:b"]);
		} finally {
			vi.useRealTimers();
		}
	});

	it.each([
		[404, 1],
		[429, 3],
		[502, 4]
	])("bounds reads per side on a persistent %i", async (status, attempts) => {
		const fetch = vi.fn<Fetch>().mockImplementation(async () => new Response(null, { status }));
		const a = file("a");
		const h = await mirrorHarness(fetch, a);
		vi.useFakeTimers();
		try {
			h.queue.want(a.key);
			await vi.runAllTimersAsync();
			expect(fetch).toHaveBeenCalledTimes(2 * attempts);
			if (status === 404)
				expect(h.entries[a.key]).toEqual({ note: "Contents could not be loaded." });
			else expect(h.entries[a.key]).toBeUndefined();

			h.queue.want(a.key);
			await vi.advanceTimersByTimeAsync(30_000);
			expect(fetch).toHaveBeenCalledTimes(2 * attempts);
			h.queue.want(a.key);
			await vi.runAllTimersAsync();
			expect(fetch).toHaveBeenCalledTimes((status === 404 ? 2 : 4) * attempts);
		} finally {
			vi.useRealTimers();
		}
	});

	it("keeps separate retry budgets and uses only the rate-limit delay after a 429", async () => {
		const a = file("a");
		a.sides!.lhs.content = "old";
		const times: number[] = [];
		const statuses = [502, 502, 502, 429, 429];
		const h = await mirrorHarness(async (input) => {
			if (!String(input).includes("getEntry")) return new Response("new");
			times.push(Date.now());
			const status = statuses.shift();
			return status
				? new Response(null, { status, headers: { "retry-after": "1" } })
				: Response.json({ mode: "0100644", size: 3 });
		}, a);
		vi.useFakeTimers();
		try {
			h.queue.want(a.key);
			await vi.runAllTimersAsync();
			expect(times).toHaveLength(6);
			for (const i of [4, 5]) {
				expect(times[i] - times[i - 1]).toBeGreaterThanOrEqual(1000);
				expect(times[i] - times[i - 1]).toBeLessThanOrEqual(1500);
			}
			expect(parseDiffInWorker).toHaveBeenCalledOnce();
		} finally {
			vi.useRealTimers();
		}
	});

	it.each([
		["1.5", 2000],
		["0", 1000],
		["120", 30_000],
		["Thu, 01 Jan 1970 00:00:05 GMT", 5000]
	] as const)("bounds the shared cooldown for Retry-After: %s", async (value, delay) => {
		const fetch = vi
			.fn<Fetch>()
			.mockImplementationOnce(
				async () => new Response(null, { status: 429, headers: { "retry-after": value } })
			)
			.mockImplementation(async () => new Response(null, { status: 404 }));
		const [a, b] = [file("a"), file("b")];
		const h = await mirrorHarness(fetch, a, b);
		vi.useFakeTimers({ now: 0 });
		try {
			h.queue.want(a.key);
			await vi.advanceTimersByTimeAsync(1);
			h.queue.want(b.key);
			await vi.advanceTimersByTimeAsync(delay - 2);
			expect(fetch).toHaveBeenCalledTimes(2);
			await vi.advanceTimersByTimeAsync(501);
			expect(fetch).toHaveBeenCalledTimes(5);
		} finally {
			vi.useRealTimers();
		}
	});

	it("never queues a file that has no sides to fetch", async () => {
		const binary = noteFile("logo.png");
		const h = harness(diffOf(binary));

		h.queue.want(binary.key);
		await settle();

		expect(fetchSides).not.toHaveBeenCalled();
	});

	it("keeps the note on a file the patch also carries", async () => {
		patchYielding([{ name: "Cargo.nix", hunks: [] }]);
		const noted = noteFile("Cargo.nix");
		const h = harness(diffOf(noted));

		await h.queue.applyPatch("/commit.diff", new AbortController().signal);
		h.queue.adopt({ [noted.key]: { name: "Cargo.nix", hunks: [] } as never });

		expect(h.entries[noted.key]).toBeUndefined();
	});

	it("fills every file the patch covers in one write", async () => {
		patchYielding([
			{ name: "a.ts", hunks: [] },
			{ name: "b.ts", hunks: [] }
		]);
		const a = file("a.ts");
		const b = file("b.ts");
		const h = harness(diffOf(a, b));

		await h.queue.applyPatch("/commit.diff", new AbortController().signal);

		expect(h.entries[a.key]).toEqual({ name: "a.ts", hunks: [] });
		expect(h.entries[b.key]).toEqual({ name: "b.ts", hunks: [] });
	});

	it("lands each streamed batch as it arrives, not only at the end", async () => {
		const a = file("a.ts");
		const b = file("b.ts");
		const seen: number[] = [];
		streamPatchInWorker.mockImplementation(
			async (_url: string, onFiles: (files: unknown[]) => void) => {
				onFiles([{ name: "a.ts", hunks: [] }]);
				seen.push(Object.keys(h.entries).length);
				onFiles([{ name: "b.ts", hunks: [] }]);
				seen.push(Object.keys(h.entries).length);
			}
		);
		const h = harness(diffOf(a, b));

		await h.queue.applyPatch("/commit.patch", new AbortController().signal);

		// the first batch is readable before the second one is parsed
		expect(seen).toEqual([1, 2]);
		expect(h.entries[b.key]).toEqual({ name: "b.ts", hunks: [] });
	});

	it("leaves a file the patch covers alone while its own fetch is in flight", async () => {
		const sides = deferred<{ oldFile: unknown; newFile: unknown }>();
		fetchSides.mockReturnValue(sides.promise);
		parseDiffInWorker.mockResolvedValue({ name: "a.ts", hunks: ["full"] });
		patchYielding([{ name: "a.ts", hunks: ["partial"] as never[] }]);
		const a = file("a.ts");
		const h = harness(diffOf(a));

		h.queue.want(a.key);
		await h.queue.applyPatch("/commit.diff", new AbortController().signal);
		expect(h.entries[a.key]).toBeUndefined();

		sides.resolve({
			oldFile: { name: "a.ts", contents: "old" },
			newFile: { name: "a.ts", contents: "new" }
		});
		await settle();

		expect(h.entries[a.key]).toEqual({ name: "a.ts", hunks: ["full"] });
	});

	it("matches a renamed file through the patch's previous name", async () => {
		patchYielding([{ name: "new.ts", prevName: "old.ts", hunks: [] }]);
		const renamed: RepoDiffFile = { ...file("new.ts"), oldName: "old.ts" };
		const h = harness(diffOf(renamed));

		await h.queue.applyPatch("/commit.diff", new AbortController().signal);

		expect(h.entries[renamed.key]).toMatchObject({ name: "new.ts" });
	});

	it("drains the file nearest the cursor first", async () => {
		const order: string[] = [];
		const gate = deferred<void>();
		fetchSides.mockImplementation(
			async (_deps: unknown, _contents: unknown, f: RepoDiffFile) => {
				order.push(f.name);
				await gate.promise;
				return {
					oldFile: { name: f.name, contents: "" },
					newFile: { name: f.name, contents: "" }
				};
			}
		);
		parseDiffInWorker.mockResolvedValue({ name: "x", hunks: [] });
		const files = Array.from({ length: 9 }, (_, index) => file(`f${index}.ts`));
		const h = harness(diffOf(...files));

		for (const f of files) h.queue.want(f.key);
		h.queue.focus(files[8].key);
		for (const f of files) h.queue.want(f.key);
		gate.resolve();
		await settle();

		expect(order.slice(0, 6)).toHaveLength(6);
		expect(order).toContain("f8.ts");
	});
});
