import { getContext } from "svelte";
import { browser } from "$app/env";
import { goto } from "$app/navigation";
import { page } from "$app/state";
import { resolve } from "$app/paths";
import { isDid } from "@atcute/lexicons/syntax";
import { COMMENT_COLLECTION } from "#lib/api/comment.ts";
import { collectionFromUri, rkeyFromUri } from "#lib/api/uri.ts";
import { notificationHref } from "#lib/components/notifications/notification.ts";
import type { NotificationSummary, NotificationType } from "#lib/components/notifications/types.ts";
import type { Notifications } from "#lib/notifications.svelte.ts";

export const FOCUS_KEY = Symbol("focus");

const STORAGE_KEY = "tangled:focus";

const FOCUS_TYPES: ReadonlySet<NotificationType> = new Set([
	"issue_created",
	"issue_reopen",
	"issue_commented",
	"pull_created",
	"pull_reopen",
	"pull_commented",
	"user_mentioned"
]);

export const focusQueue = (rows: NotificationSummary[]): NotificationSummary[] =>
	rows
		.filter(
			(row) =>
				!row.read &&
				FOCUS_TYPES.has(row.type) &&
				row.subject !== undefined &&
				row.repo !== undefined &&
				!isDid(row.repo.name)
		)
		.sort((a, b) => a.createdAt.localeCompare(b.createdAt));

export const onFocusItem = (pathname: string, item: NotificationSummary): boolean => {
	const href = notificationHref(item);
	return pathname === href || pathname.startsWith(`${href}/`);
};

export interface Focus {
	readonly active: boolean;
	readonly current: NotificationSummary | undefined;
	readonly remaining: number;
	readonly moving: boolean;
	begin(): Promise<void>;
	next(): Promise<void>;
	end(): Promise<void>;
	start(): () => void;
}

const readStored = (): string | null => {
	try {
		return localStorage.getItem(STORAGE_KEY);
	} catch {
		return null;
	}
};

const writeStored = (did: string | null) => {
	try {
		if (did) localStorage.setItem(STORAGE_KEY, did);
		else localStorage.removeItem(STORAGE_KEY);
	} catch {
		return;
	}
};

const visit = (href: string) => goto(resolve(href as "/"));

const ARRIVAL_WAIT = 5_000;

const anchorOf = (item: NotificationSummary): string | undefined =>
	collectionFromUri(item.uri) === COMMENT_COLLECTION
		? `comment-${rkeyFromUri(item.uri)}`
		: undefined;

const revealWhenRendered = (id: string): (() => void) => {
	const reveal = () => {
		const target = document.getElementById(id);
		if (!target) return false;
		target.scrollIntoView({ block: "center" });
		return true;
	};
	if (reveal()) return () => {};
	const observer = new MutationObserver(() => {
		if (reveal()) stop();
	});
	const timer = setTimeout(() => stop(), ARRIVAL_WAIT);
	const stop = () => {
		observer.disconnect();
		clearTimeout(timer);
	};
	observer.observe(document.body, { childList: true, subtree: true });
	return stop;
};

export const createFocus = (
	notifications: Notifications,
	currentDid: () => string | null
): Focus => {
	let focusing = $state<string | null>(browser ? readStored() : null);
	let rows = $state<NotificationSummary[]>([]);
	let loaded = $state(false);
	let moving = $state(false);
	let arriving = $state<NotificationSummary | null>(null);

	const active = $derived(focusing !== null && focusing === currentDid());
	const queue = $derived(focusQueue(notifications.overlay(rows)));

	let loading: Promise<NotificationSummary[]> | undefined;
	const load = () =>
		(loading ??= notifications
			.list({ read: "unread", category: "work", limit: 100 })
			.then((incoming) => {
				rows = incoming;
				loaded = true;
				return focusQueue(notifications.overlay(incoming));
			})
			.catch(() => focusQueue(notifications.overlay(rows)))
			.finally(() => (loading = undefined)));

	const stop = () => {
		focusing = null;
		loaded = false;
		rows = [];
		writeStored(null);
	};

	const move = async (step: () => Promise<NotificationSummary[]>) => {
		if (moving) return;
		moving = true;
		try {
			const first = (await step())[0];
			if (first) {
				arriving = first;
				setTimeout(() => {
					if (arriving === first) arriving = null;
				}, ARRIVAL_WAIT);
				return await visit(notificationHref(first));
			}
			stop();
			await visit("/notifications");
		} finally {
			moving = false;
		}
	};

	const begin = () =>
		move(() => {
			const did = currentDid();
			if (!did) return Promise.resolve([]);
			focusing = did;
			writeStored(did);
			return load();
		});

	const next = () =>
		move(async () => {
			const current = queue[0];
			if (current) await notifications.setRead(current.uri, true);
			return queue;
		});

	const end = () => {
		stop();
		return visit("/notifications");
	};

	const start = () => {
		const onStorage = (event: StorageEvent) => {
			if (event.key !== STORAGE_KEY) return;
			focusing = event.newValue;
			if (!event.newValue) rows = [];
		};
		window.addEventListener("storage", onStorage);
		const stopEffects = $effect.root(() => {
			$effect(() => {
				if (!active) return;
				void load();
				return notifications.watch(() => void load());
			});
			$effect(() => {
				if (active && loaded && !moving && queue.length === 0) stop();
			});
			$effect(() => {
				if (arriving && onFocusItem(page.url.pathname, arriving)) arriving = null;
			});
			let revealed: string | null = null;
			$effect(() => {
				const item = active ? queue[0] : undefined;
				if (!item || !onFocusItem(page.url.pathname, item)) {
					revealed = null;
					return;
				}
				if (revealed === item.uri) return;
				revealed = item.uri;
				const anchor = anchorOf(item);
				if (anchor) return revealWhenRendered(anchor);
			});
		});
		return () => {
			window.removeEventListener("storage", onStorage);
			stopEffects();
		};
	};

	return {
		get active() {
			return active;
		},
		get current() {
			return active ? queue[0] : undefined;
		},
		get remaining() {
			return active ? Math.max(0, queue.length - 1) : 0;
		},
		get moving() {
			return moving || arriving !== null;
		},
		begin,
		next,
		end,
		start
	};
};

export const getFocus = () => getContext<Focus | undefined>(FOCUS_KEY);
