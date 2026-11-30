import { ClientResponseError } from "#lib/api/client.ts";
import type { FileDiffMetadata } from "@pierre/diffs";
import {
	fetchSides,
	type RepoDiff,
	type RepoDiffDeps,
	type RepoDiffFile
} from "#lib/api/repoDiff.ts";
import { parseDiffInWorker, streamPatchInWorker } from "#lib/components/repo/diffRpc.ts";
import type { DiffEntry } from "#lib/components/repo/fileDiff.ts";

export type { DiffEntry };

export interface DiffQueueHost {
	deps: () => RepoDiffDeps;
	diff: () => RepoDiff;
	entry: (key: string) => DiffEntry | undefined;
	put: (parsed: Record<string, DiffEntry>) => void;
	/** true while a patch is still expected to deliver the whole diff */
	patchExpected?: () => boolean;
}

export interface DiffQueue {
	focus: (key: string) => void;
	want: (key: string) => void;
	/** fetches this file ahead of everything else, without waiting for a patch */
	prioritize: (key: string) => void;
	/** re-pumps files parked while a patch was expected; call when it settles */
	drain: () => void;
	applyPatch: (url: string, signal: AbortSignal) => Promise<void>;
	/** hands the queue files someone else already parsed, so it stops chasing them */
	adopt: (parsed: Record<string, DiffEntry>) => void;
	whole: (key: string) => boolean;
	destroy: () => void;
}

const CONCURRENCY = 6;
const MAX_WAIT_MS = 30_000;
const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const retryAfterMs = (value: string | null) => {
	let delay = 2000;
	if (value && /^\d+$/.test(value)) delay = Number(value) * 1000;
	else if (value) {
		const date = new Date(value);
		if (Number.isFinite(date.getTime()) && date.toUTCString() === value)
			delay = date.getTime() - Date.now();
	}
	return Math.min(MAX_WAIT_MS, Math.max(1000, delay));
};

export const createDiffQueue = (host: DiffQueueHost): DiffQueue => {
	let running = 0;
	const pending = new Set<string>();
	const urgent = new Set<string>();
	const inFlight = new Set<string>();
	const replacing = new Set<string>();
	const tried = new Set<string>();
	const retryAt = new Map<string, number>();
	// file order is monotonic down the page, so index distance stands in for
	// pixels
	let focusIndex = 0;

	let indexed: {
		files: RepoDiffFile[];
		byKey: Map<string, { file: RepoDiffFile; index: number }>;
	};
	const byKey = () => {
		const files = host.diff().files;
		if (indexed?.files !== files)
			indexed = {
				files,
				byKey: new Map(files.map((file, index) => [file.key, { file, index }]))
			};
		return indexed.byKey;
	};

	const canReadSides = (key: string) =>
		(retryAt.get(key) ?? 0) <= Date.now() && byKey().get(key)?.file.sides;

	const nextKey = (): string | undefined => {
		const index = byKey();
		let best: string | undefined;
		let bestDistance = Infinity;
		for (const key of pending) {
			const distance = Math.abs((index.get(key)?.index ?? 0) - focusIndex);
			if (distance < bestDistance) {
				best = key;
				bestDistance = distance;
			}
		}
		return best;
	};

	const pump = () => {
		// one patch request beats two blob fetches per file, so while one is on its
		// way the wanted files wait for it. what the patch does not carry stays
		// queued and is fetched the moment it settles, either way
		while (running < CONCURRENCY) {
			const key =
				urgent.values().next().value ?? (host.patchExpected?.() ? undefined : nextKey());
			if (!key) return;
			urgent.delete(key);
			pending.delete(key);
			const file = byKey().get(key)?.file;
			if (file) void fill(file);
		}
	};

	let pausedUntil = 0;
	let destroyed = false;
	const readSide = async (load: () => Promise<string | null>) => {
		const deadline = Date.now() + MAX_WAIT_MS;
		let rateRetries = 0;
		let errorRetries = 0;
		while (!destroyed) {
			const wait = pausedUntil - Date.now();
			if (wait > 0) {
				if (pausedUntil > deadline) return undefined;
				await sleep(wait + Math.random() * 500);
				continue;
			}
			try {
				return await load();
			} catch (cause) {
				if (cause instanceof ClientResponseError && cause.status === 429) {
					const delay = retryAfterMs(cause.headers.get("retry-after"));
					pausedUntil = Math.max(pausedUntil, Date.now() + delay);
					if (rateRetries++ >= 2) return undefined;
					continue;
				}
				const transient =
					cause instanceof ClientResponseError
						? cause.status >= 500
						: cause instanceof TypeError;
				if (!transient) return null;
				if (errorRetries >= 3) return undefined;
				await sleep(300 * 3 ** errorRetries++ + Math.random() * 200);
			}
		}
		return undefined;
	};

	const fill = async (file: RepoDiffFile) => {
		running++;
		inFlight.add(file.key);
		try {
			if (host.entry(file.key) && !replacing.has(file.key)) return;
			const contents = await fetchSides(host.deps(), host.diff().contents, file, readSide);
			if (destroyed) return;
			if (!contents) {
				retryAt.set(file.key, Date.now() + MAX_WAIT_MS);
				tried.delete(file.key);
				return;
			}
			retryAt.delete(file.key);
			if (!("oldFile" in contents)) {
				host.put({ [file.key]: { note: contents.note } });
			} else {
				// pierre caches highlights by these keys, and a path alone repeats across a pull's versions
				host.put({
					[file.key]: await parseDiffInWorker(
						{
							...contents.oldFile,
							cacheKey: `${file.key}:old:${file.sides?.lhs.oid ?? ""}`
						},
						{
							...contents.newFile,
							cacheKey: `${file.key}:new:${file.sides?.rhs.oid ?? ""}`
						}
					)
				});
			}
		} catch {
			// the patch may have delivered this file while the fetch was failing, and
			// a real diff beats an error note
			if (!host.entry(file.key)) {
				host.put({ [file.key]: { note: "Contents could not be loaded." } });
			}
		} finally {
			inFlight.delete(file.key);
			replacing.delete(file.key);
			running--;
			pump();
		}
	};

	return {
		destroy: () => {
			destroyed = true;
			pending.clear();
			urgent.clear();
		},
		focus: (key) => {
			focusIndex = byKey().get(key)?.index ?? focusIndex;
		},
		want: (key) => {
			if (host.entry(key) || pending.has(key) || inFlight.has(key) || !canReadSides(key))
				return;
			pending.add(key);
			pump();
		},
		prioritize: (key) => {
			if (host.entry(key) || inFlight.has(key) || !canReadSides(key)) return;
			urgent.add(key);
			pump();
		},
		drain: () => pump(),
		whole: (key) => {
			if (tried.has(key)) return pending.has(key) || inFlight.has(key);
			if (!canReadSides(key)) return false;
			tried.add(key);
			replacing.add(key);
			pending.add(key);
			pump();
			return true;
		},
		adopt: (parsed) => {
			const landing: Record<string, DiffEntry> = {};
			for (const [key, value] of Object.entries(parsed)) {
				// a file already being fetched keeps its own result: that one carries
				// the whole file, so its context can still be expanded
				if (host.entry(key) || inFlight.has(key) || byKey().get(key)?.file.note) continue;
				landing[key] = value;
				pending.delete(key);
			}
			if (Object.keys(landing).length) host.put(landing);
		},
		applyPatch: async (url, signal) => {
			// the worker streams the body and answers in batches, so the first files
			// land about a second in instead of after the whole patch has arrived
			const land = (files: FileDiffMetadata[]) => {
				if (signal.aborted) return;
				const byName: Record<string, FileDiffMetadata> = {};
				for (const parsed of files) {
					byName[parsed.name] = parsed;
					if (parsed.prevName) byName[parsed.prevName] = parsed;
				}
				const landed: Record<string, DiffEntry> = {};
				for (const file of index.values()) {
					// keep sides already landed or on the wire: that diff carries the whole
					// file, so its context can still be expanded
					if (file.file.note || host.entry(file.file.key) || inFlight.has(file.file.key))
						continue;
					const parsed =
						byName[file.file.name] ??
						(file.file.oldName ? byName[file.file.oldName] : undefined);
					if (!parsed) continue;
					landed[file.file.key] = parsed;
					pending.delete(file.file.key);
				}
				if (Object.keys(landed).length) host.put(landed);
			};

			const index = byKey();
			await streamPatchInWorker(url, land, signal);
		}
	};
};
