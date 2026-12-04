import * as v from "@atcute/lexicons/validations";
import type { BobbinContext } from "#lib/api/client.ts";
import {
	mentionHistoryItemSchema,
	mentionHistoryWriterSchema,
	type MentionHistoryItem
} from "#lib/api/lexicons/types/org/tangled/temp/actor/defs.ts";
import { editMentionHistory, type MentionHistory } from "#lib/api/preferences.ts";
import { INVALID_HANDLE } from "#lib/api/profileIdentifier.ts";
import { datetimeOf } from "#lib/api/syntax.ts";
import { mentionedPeople } from "#lib/components/ui/mentionPeople.ts";
import type { MarkdownMention } from "#lib/markup/mentions.ts";

const HISTORY_LIMIT = 50;
const SYNC_DELAY = 2_000;
const historyKey = (did: string) => `tangled.mentionHistory.${did}`;

const itemsSchema = v.array(mentionHistoryItemSchema);
const batchSchema = v.object({ writer: mentionHistoryWriterSchema, items: itemsSchema });
const localSchema = v.object({
	writerId: v.optional(v.string()),
	sequence: v.integer(),
	cached: itemsSchema,
	pending: itemsSchema,
	batch: v.optional(batchSchema)
});
type LocalHistory = v.InferOutput<typeof localSchema>;
type Batch = v.InferOutput<typeof batchSchema>;

const emptyHistory = (): LocalHistory => ({ sequence: 0, cached: [], pending: [] });
const fallback = new Map<string, LocalHistory>();
const syncers = new Map<string, () => void>();
const changes = new EventTarget();

export const watchMentionHistory = (did: string, listener: () => void) => {
	const key = historyKey(did);
	const onStorage = (event: StorageEvent) => {
		if (event.key === key) listener();
	};
	changes.addEventListener(key, listener);
	window.addEventListener("storage", onStorage);
	return () => {
		changes.removeEventListener(key, listener);
		window.removeEventListener("storage", onStorage);
	};
};

const readHistory = (did: string): LocalHistory => {
	const volatile = fallback.get(did);
	if (volatile) return volatile;
	try {
		const stored: unknown = JSON.parse(localStorage.getItem(historyKey(did)) ?? "null");
		const history = v.safeParse(localSchema, stored);
		if (history.ok) return history.value;
		if (!Array.isArray(stored)) return emptyHistory();

		// The old browser-only list has counts but no timestamps or remote contribution.
		const pending = stored.slice(0, HISTORY_LIMIT).flatMap((item: unknown, index) => {
			if (typeof item !== "object" || item === null) return [];
			const entry = v.safeParse(mentionHistoryItemSchema, {
				...item,
				lastMentionedAt: new Date(HISTORY_LIMIT - index).toISOString()
			});
			return entry.ok ? [entry.value] : [];
		});
		return { ...emptyHistory(), pending };
	} catch {
		return emptyHistory();
	}
};

const storeHistory = (did: string, history: LocalHistory) => {
	try {
		localStorage.setItem(historyKey(did), JSON.stringify(history));
		fallback.delete(did);
	} catch {
		fallback.set(did, history);
	}
};

const locked = <T>(key: string, run: () => T | Promise<T>): Promise<T> => {
	const locks = globalThis.navigator?.locks;
	return locks ? locks.request(key, run) : Promise.resolve().then(run);
};

const mentionedAt = (item: MentionHistoryItem) => Date.parse(item.lastMentionedAt);
const newestFirst = (a: MentionHistoryItem, b: MentionHistoryItem) =>
	mentionedAt(b) - mentionedAt(a);

const addItems = (...lists: readonly MentionHistoryItem[][]): MentionHistoryItem[] => {
	const people = new Map<string, MentionHistoryItem>();
	for (const item of lists.flat()) {
		if (item.handle === INVALID_HANDLE) continue;
		const existing = people.get(item.did);
		if (!existing) {
			people.set(item.did, item);
			continue;
		}
		const latest = newestFirst(existing, item) >= 0 ? item : existing;
		people.set(item.did, { ...latest, count: existing.count + item.count });
	}
	return [...people.values()].sort(newestFirst).slice(0, HISTORY_LIMIT);
};

export const frequentMentions = (did: string | undefined): MentionHistoryItem[] => {
	if (!did) return [];
	const { cached, batch, pending } = readHistory(did);
	return addItems(cached, batch?.items ?? [], pending).sort(
		(a, b) => b.count - a.count || newestFirst(a, b)
	);
};

export const rememberMentions = async (author: string, mentions: readonly MarkdownMention[]) => {
	const lastMentionedAt = datetimeOf(new Date().toISOString());
	const people = new Map(
		mentionedPeople(mentions)
			.filter(({ did, handle }) => did !== author && handle !== INVALID_HANDLE)
			.map((person) => [person.did, { ...person, count: 1, lastMentionedAt }])
	);
	if (!people.size) return;
	await locked(historyKey(author), () => {
		const history = readHistory(author);
		storeHistory(author, {
			...history,
			pending: addItems(history.pending, [...people.values()])
		});
	});
	changes.dispatchEvent(new Event(historyKey(author)));
	syncers.get(author)?.();
};

const takeBatch = (did: string): Batch | undefined => {
	const history = readHistory(did);
	if (history.batch || !history.pending.length) return history.batch;
	const id = history.writerId ?? crypto.randomUUID();
	const sequence = history.sequence + 1;
	const batch = { writer: { id, sequence }, items: history.pending };
	// Keep the same batch across reloads and lost responses.
	storeHistory(did, { ...history, writerId: id, sequence, batch, pending: [] });
	return batch;
};

const applyBatch = (history: MentionHistory, batch: Batch): MentionHistory => {
	const { writer, items } = batch;
	const previous = history.writers.find(({ id }) => id === writer.id);
	if (previous && previous.sequence >= writer.sequence) return history;
	return {
		items: addItems(history.items, items),
		writers: [...history.writers.filter(({ id }) => id !== writer.id), writer]
	};
};

export const syncMentionHistory = (ctx: BobbinContext, did: string): Promise<boolean> =>
	locked(`${historyKey(did)}.sync`, async () => {
		const batch = await locked(historyKey(did), () => takeBatch(did));
		const saved = await editMentionHistory(ctx, (history) =>
			batch ? applyBatch(history, batch) : history
		);
		return locked(historyKey(did), () => {
			const history = readHistory(did);
			if (
				history.batch &&
				(history.batch.writer.id !== batch?.writer.id ||
					history.batch.writer.sequence !== batch?.writer.sequence)
			)
				return history.pending.length > 0;
			storeHistory(did, { ...history, batch: undefined, cached: saved.items });
			changes.dispatchEvent(new Event(historyKey(did)));
			return history.pending.length > 0;
		});
	});

export const connectMentionHistory = (ctx: BobbinContext, did: string) => {
	let timer: ReturnType<typeof setTimeout> | undefined;
	let active = true;
	const sync = () => {
		timer = undefined;
		void syncMentionHistory(ctx, did).then(
			(pending) => {
				if (active && pending) schedule();
			},
			() => {
				// Keep the batch for the next comment, focus, reconnect, or sign-in.
			}
		);
	};
	const schedule = () => {
		timer ??= setTimeout(sync, SYNC_DELAY);
	};
	syncers.set(did, schedule);
	window.addEventListener("online", schedule);
	window.addEventListener("focus", schedule);
	schedule();
	return () => {
		active = false;
		clearTimeout(timer);
		if (syncers.get(did) === schedule) syncers.delete(did);
		window.removeEventListener("online", schedule);
		window.removeEventListener("focus", schedule);
	};
};
