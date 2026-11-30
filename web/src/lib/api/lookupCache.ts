import { isDid } from "@atcute/lexicons/syntax";

type Entry = { value: Promise<unknown>; expires: number; tags: Set<string>; settled: boolean };

export interface LookupStats {
	hits: number;
	misses: number;
	evictions: number;
	clears: number;
}

const MAX_ENTRIES = 10_000;

export const didTag = (did: string) => `did:${did}`;
export const handleTag = (handle: string) => `handle:${handle.toLowerCase()}`;
export const identifierTag = (identifier: string) =>
	isDid(identifier) ? didTag(identifier) : handleTag(identifier);

// shared by every request on the server. does nothing until configure() sets a ttl
export class LookupCache {
	#ttlMs: number;
	#shareable: () => boolean = () => true;
	readonly #entries = new Map<string, Entry>();
	readonly #tagged = new Map<string, Set<string>>();
	stats: LookupStats = { hits: 0, misses: 0, evictions: 0, clears: 0 };

	constructor(ttlMs = 0) {
		this.#ttlMs = ttlMs;
	}

	get size(): number {
		return this.#entries.size;
	}

	// shareable says whether the current request's answers may be shown to anyone
	configure(ttlMs: number, shareable: () => boolean = () => true): void {
		this.#ttlMs = ttlMs;
		this.#shareable = shareable;
		this.clear();
	}

	// tagsOf adds more tags once the value has loaded. undefined drops the entry
	lookup<T>(
		key: string,
		tags: readonly string[],
		load: () => Promise<T>,
		tagsOf: (value: T) => readonly string[] | undefined,
		maxAgeMs = Infinity
	): Promise<T> {
		const ttlMs = Math.min(this.#ttlMs, maxAgeMs);
		if (ttlMs <= 0) return load();
		const now = Date.now();
		const shareable = this.#shareable();
		const hit = this.#entries.get(key);
		if (hit && hit.expires > now) {
			// an entry still loading may turn out to be a stranger's miss
			if (hit.settled || shareable) {
				this.stats.hits++;
				return hit.value as Promise<T>;
			}
		} else if (hit) this.#drop(key);
		this.stats.misses++;
		// a stranger arriving while it loads would share the promise
		if (!shareable) return load();

		const value = load();
		const entry: Entry = { value, expires: now + ttlMs, tags: new Set(), settled: false };
		this.#entries.set(key, entry);
		for (const tag of tags) this.#tag(key, entry, tag);
		if (this.#entries.size > MAX_ENTRIES) {
			const oldest = this.#entries.keys().next().value;
			if (oldest !== undefined) this.#drop(oldest);
		}

		value.then(
			(loaded) => {
				if (this.#entries.get(key) !== entry) return;
				const more = tagsOf(loaded);
				if (more === undefined) return this.#drop(key);
				for (const tag of more) this.#tag(key, entry, tag);
				entry.settled = true;
			},
			() => {
				if (this.#entries.get(key) === entry) this.#drop(key);
			}
		);
		return value;
	}

	evict(tags: readonly string[]): number {
		let evicted = 0;
		for (const tag of tags) {
			for (const key of [...(this.#tagged.get(tag) ?? [])]) {
				this.#drop(key);
				evicted++;
			}
		}
		this.stats.evictions += evicted;
		return evicted;
	}

	clear(): void {
		this.#entries.clear();
		this.#tagged.clear();
		this.stats.clears++;
	}

	#tag(key: string, entry: Entry, tag: string): void {
		entry.tags.add(tag);
		let keys = this.#tagged.get(tag);
		if (!keys) this.#tagged.set(tag, (keys = new Set()));
		keys.add(key);
	}

	#drop(key: string): void {
		const entry = this.#entries.get(key);
		if (!entry) return;
		this.#entries.delete(key);
		for (const tag of entry.tags) {
			const keys = this.#tagged.get(tag);
			keys?.delete(key);
			if (keys?.size === 0) this.#tagged.delete(tag);
		}
	}
}

export const lookups = new LookupCache();
