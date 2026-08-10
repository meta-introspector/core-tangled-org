import { browser } from "$app/environment";
import { isEmoji, normalizeEmoji } from "./emoji";
import { rankFrequent, type Use } from "./frequency";

const KEY = "tangled:emoji-frequent";
// enough history to rank from without letting the entry grow forever
const KEEP = 36;

function read(): Use[] {
	if (!browser) return [];
	try {
		const raw = localStorage.getItem(KEY);
		if (!raw) return [];
		const parsed: unknown = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		return parsed.filter(
			(entry): entry is Use =>
				typeof entry === "object" &&
				entry !== null &&
				isEmoji((entry as Use).char) &&
				typeof (entry as Use).count === "number" &&
				typeof (entry as Use).at === "number"
		);
	} catch {
		return [];
	}
}

let uses = $state<Use[]>(read());

function persist() {
	if (!browser) return;
	try {
		localStorage.setItem(KEY, JSON.stringify(uses));
	} catch {
		// a full quota is not worth failing a reaction over
	}
}

export function recordEmojiUse(raw: string): void {
	if (!isEmoji(raw)) return;
	const char = normalizeEmoji(raw);
	const now = Date.now();
	const existing = uses.find((use) => use.char === char);
	uses = existing
		? uses.map((use) => (use.char === char ? { ...use, count: use.count + 1, at: now } : use))
		: [...uses, { char, count: 1, at: now }];
	if (uses.length > KEEP) {
		uses = [...uses].sort((a, b) => b.count - a.count || b.at - a.at).slice(0, KEEP);
	}
	persist();
}

export function clearEmojiUses(): void {
	uses = [];
	if (browser) localStorage.removeItem(KEY);
}

export function frequentEmoji(fallback: string[], limit = 9): string[] {
	return rankFrequent(uses, fallback, limit);
}
