import { getContext, untrack } from "svelte";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { createBobbinClient } from "#lib/api/client.ts";
import { createDeliberiClient, type DeliberiContext } from "#lib/api/deliberi.ts";
import {
	getUnreadCount,
	hydrateNotifications,
	listNotifications,
	markAllNotificationsRead,
	markEntityNotificationsRead,
	updateNotificationSeen
} from "#lib/api/notifications.ts";
import type {
	CategoryFilter,
	NotificationSummary,
	ReadFilter
} from "#lib/components/notifications/types.ts";
import type { Auth } from "#lib/auth.svelte.ts";

export const NOTIFICATIONS_KEY = Symbol("notifications");

const POLL_INTERVAL = 15_000;
const WAKE_DELAY = 2_500;

export interface NotificationQuery {
	read?: ReadFilter;
	category?: CategoryFilter;
	limit?: number;
}

export interface Notifications {
	readonly unread: number;
	overlay(rows: NotificationSummary[]): NotificationSummary[];
	/** rows as the server returned them, empty when signed out or deliberi is unconfigured */
	list(query?: NotificationQuery): Promise<NotificationSummary[]>;
	setRead(uri: string, read: boolean): Promise<void>;
	markAllRead(): Promise<void>;
	markEntityVisited(entityUri: string): Promise<void>;
	/** rerun `task` on the poll interval while the tab is visible; the returned function stops it */
	watch(task: () => void | Promise<void>): () => void;
	/** keep the unread badge fresh app-wide; the returned function stops it */
	start(): () => void;
}

const unreadOf = (rows: NotificationSummary[]) => rows.filter((row) => !row.read).length;

export const retainRows = (
	current: NotificationSummary[],
	incoming: NotificationSummary[]
): NotificationSummary[] => {
	const fresh = new SvelteMap(incoming.map((row) => [row.uri, row]));
	const kept = current.filter((row) => !fresh.has(row.uri));
	return [...incoming, ...kept].sort((a, b) => b.createdAt.localeCompare(a.createdAt));
};

// the account-wide count and the per-row read state move together here, so no
// caller can advance one without the other
const createReadState = (initial: number) => {
	let unread = $state(initial);
	const reads = new SvelteMap<string, boolean>();

	return {
		get unread() {
			return unread;
		},
		overlay: (rows: NotificationSummary[]): NotificationSummary[] =>
			rows.map((row) => {
				const read = reads.get(row.uri) ?? row.read;
				return read === row.read ? row : { ...row, read };
			}),
		setCount: (total: number) => {
			unread = total;
		},
		seed: (rows: NotificationSummary[], total: number) => {
			unread = total;
			for (const row of rows) reads.set(row.uri, row.read);
		},
		mark: (uri: string, read: boolean): boolean => {
			if (reads.get(uri) === read) return false;
			reads.set(uri, read);
			unread = Math.max(0, unread + (read ? -1 : 1));
			return true;
		},
		markAll: () => {
			for (const uri of reads.keys()) reads.set(uri, true);
			unread = 0;
		},
		resync: async (deliberi: DeliberiContext) => {
			unread = await getUnreadCount(deliberi)
				.then((r) => r.count)
				.catch(() => unread);
		}
	};
};

export const createNotifications = (
	auth: Auth,
	deliberiUrl: string | undefined,
	bobbinUrl: string
): Notifications => {
	const state = createReadState(0);

	let writes = 0;
	let epoch = 0;

	const client = async (): Promise<DeliberiContext | null> => {
		const did = auth.currentDid;
		if (!did || !deliberiUrl) return null;
		// the agent lands after the did and shouldn't load the list again
		const agent = await untrack(
			() => auth.agent ?? auth.agentFor(did, { relogin: false }).catch(() => null)
		);
		return agent ? createDeliberiClient({ deliberiUrl, agent }) : null;
	};

	// the bell and a page's own list load together and share one count
	let counting: { did: string; count: Promise<{ count: number }> } | null = null;
	const unreadCount = (deliberi: DeliberiContext) => {
		const did = deliberi.agent.sub;
		if (counting?.did !== did) {
			const count = getUnreadCount(deliberi).finally(() => {
				if (counting?.count === count) counting = null;
			});
			counting = { did, count };
		}
		return counting.count;
	};

	const list = async (query: NotificationQuery = {}): Promise<NotificationSummary[]> => {
		const started = epoch;
		const deliberi = await client();
		if (!deliberi) return [];
		const [count, page] = await Promise.all([
			unreadCount(deliberi),
			listNotifications(deliberi, {
				read: query.read,
				category: query.category === "all" ? undefined : query.category,
				limit: query.limit
			})
		]);
		const rows = await hydrateNotifications(
			createBobbinClient({ serviceUrl: bobbinUrl }),
			page.notifications
		);
		if (writes === 0 && started === epoch) state.seed(rows, count.count);
		return rows;
	};

	const write = async (task: () => Promise<void>) => {
		writes++;
		try {
			await task();
		} finally {
			writes--;
			epoch++;
		}
	};

	const setRead = async (uri: string, read: boolean): Promise<void> => {
		if (!state.mark(uri, read)) return;
		const deliberi = await client();
		if (!deliberi) return;
		await write(() =>
			updateNotificationSeen(deliberi, { uri, read }).catch(() => state.resync(deliberi))
		);
	};

	const markAllRead = async (): Promise<void> => {
		state.markAll();
		const deliberi = await client();
		if (!deliberi) return;
		await write(() => markAllNotificationsRead(deliberi).catch(() => state.resync(deliberi)));
	};

	const markEntityVisited = async (entityUri: string): Promise<void> => {
		// yield first so the call lands outside the $effect that invoked it
		await Promise.resolve();
		const deliberi = await client();
		if (!deliberi) return;
		await write(async () => {
			await markEntityNotificationsRead(deliberi, entityUri).catch(() => {});
			await state.resync(deliberi);
		});
	};

	const refreshCount = async () => {
		const started = epoch;
		const deliberi = await client();
		if (!deliberi || writes > 0 || started !== epoch) return;
		const count = await getUnreadCount(deliberi)
			.then((r) => r.count)
			.catch(() => undefined);
		if (count === undefined || writes > 0 || started !== epoch) return;
		state.setCount(count);
	};

	const tasks = new SvelteSet<() => void | Promise<void>>();
	const inFlight = new SvelteSet<() => void | Promise<void>>();
	let countingIdle = false;
	let timer: ReturnType<typeof setInterval> | undefined;
	let wakeTimer: ReturnType<typeof setTimeout> | undefined;

	const tick = () => {
		if (typeof document === "undefined" || document.hidden || wakeTimer !== undefined) return;
		if (tasks.size === 0) {
			if (countingIdle) return;
			countingIdle = true;
			void refreshCount()
				.catch(() => {})
				.finally(() => (countingIdle = false));
			return;
		}
		for (const task of tasks) {
			if (inFlight.has(task)) continue;
			inFlight.add(task);
			void Promise.resolve()
				.then(task)
				.catch(() => {})
				.finally(() => inFlight.delete(task));
		}
	};

	const cancelWake = () => {
		clearTimeout(wakeTimer);
		wakeTimer = undefined;
	};

	const onVisibilityChange = () => {
		cancelWake();
		if (document.hidden) return;
		wakeTimer = setTimeout(() => {
			wakeTimer = undefined;
			tick();
		}, WAKE_DELAY);
	};

	const watch = (task: () => void | Promise<void>): (() => void) => {
		tasks.add(task);
		return () => {
			tasks.delete(task);
			inFlight.delete(task);
		};
	};

	const start = (): (() => void) => {
		if (timer !== undefined || typeof document === "undefined") return () => {};
		timer = setInterval(tick, POLL_INTERVAL);
		document.addEventListener("visibilitychange", onVisibilityChange);
		if (tasks.size === 0) tick();
		return () => {
			clearInterval(timer);
			cancelWake();
			timer = undefined;
			document.removeEventListener("visibilitychange", onVisibilityChange);
		};
	};

	return {
		get unread() {
			return state.unread;
		},
		overlay: state.overlay,
		list,
		setRead,
		markAllRead,
		markEntityVisited,
		watch,
		start
	};
};

/** storybook and tests: same surface, no network */
export const createFixtureNotifications = (rows: NotificationSummary[]): Notifications => {
	const state = createReadState(unreadOf(rows));
	state.seed(rows, unreadOf(rows));

	return {
		get unread() {
			return state.unread;
		},
		overlay: state.overlay,
		list: async (query = {}) => {
			const matching = state
				.overlay(rows)
				.filter((row) => query.read !== "unread" || !row.read);
			return query.limit === undefined ? matching : matching.slice(0, query.limit);
		},
		setRead: async (uri, read) => void state.mark(uri, read),
		markAllRead: async () => state.markAll(),
		markEntityVisited: async () => {},
		watch: () => () => {},
		start: () => () => {}
	};
};

export const getNotifications = () => getContext<Notifications>(NOTIFICATIONS_KEY);
