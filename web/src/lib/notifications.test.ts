import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
	getUnreadCount,
	hydrateNotifications,
	listNotifications,
	updateNotificationSeen
} from "#lib/api/notifications.ts";
import type { Auth } from "#lib/auth.svelte.ts";
import {
	createFixtureNotifications,
	createNotifications,
	retainRows
} from "#lib/notifications.svelte.ts";
import { notifications } from "#lib/components/notifications/mock.ts";
import type { NotificationSummary } from "#lib/components/notifications/types.ts";

vi.mock("#lib/api/notifications.ts", () => ({
	getUnreadCount: vi.fn(),
	hydrateNotifications: vi.fn(async () => []),
	listNotifications: vi.fn(async () => ({ notifications: [] })),
	markAllNotificationsRead: vi.fn(),
	markEntityNotificationsRead: vi.fn(),
	updateNotificationSeen: vi.fn()
}));

const rows: NotificationSummary[] = notifications.map((notification, index) => ({
	...notification,
	uri: `at://mock/notif/${index}`,
	read: index % 2 === 1
}));

const unreadRow = rows.find((row) => !row.read)!;
const readRow = rows.find((row) => row.read)!;
const baseline = rows.filter((row) => !row.read).length;

const readOf = (
	service: { overlay(rows: NotificationSummary[]): NotificationSummary[] },
	uri: string
) => service.overlay(rows).find((row) => row.uri === uri)!.read;

describe("notification read state", () => {
	it("moves the count with the row it marked", async () => {
		const service = createFixtureNotifications(rows);
		expect(service.unread).toBe(baseline);

		await service.setRead(unreadRow.uri, true);
		expect(service.unread).toBe(baseline - 1);
		expect(readOf(service, unreadRow.uri)).toBe(true);

		await service.setRead(unreadRow.uri, false);
		expect(service.unread).toBe(baseline);
		expect(readOf(service, unreadRow.uri)).toBe(false);
	});

	it("ignores a mark that changes nothing", async () => {
		const service = createFixtureNotifications(rows);

		await service.setRead(unreadRow.uri, true);
		await service.setRead(unreadRow.uri, true);
		await service.setRead(readRow.uri, true);

		expect(service.unread).toBe(baseline - 1);
	});

	it("empties the count and every known row on mark all read", async () => {
		const service = createFixtureNotifications(rows);

		await service.markAllRead();

		expect(service.unread).toBe(0);
		expect(service.overlay(rows).every((row) => row.read)).toBe(true);
	});
});

describe("list", () => {
	const alice = "did:plc:alice";
	const auth = { currentDid: alice, agent: { sub: alice } } as unknown as Auth;
	const mockedCount = vi.mocked(getUnreadCount);
	const create = () =>
		createNotifications(auth, "https://notifs.example", "https://bobbin.example");

	beforeEach(() => {
		vi.clearAllMocks();
		mockedCount.mockResolvedValue({ count: 3 });
	});

	it("asks for the unread count once when two lists load together", async () => {
		const service = create();

		await Promise.all([service.list({ read: "unread", limit: 5 }), service.list({ limit: 5 })]);

		expect(mockedCount).toHaveBeenCalledTimes(1);
		expect(listNotifications).toHaveBeenCalledTimes(2);
		expect(hydrateNotifications).toHaveBeenCalledTimes(2);
		expect(service.unread).toBe(3);
	});

	it("asks again once the earlier count has landed", async () => {
		const service = create();

		await service.list();
		mockedCount.mockResolvedValue({ count: 1 });
		await service.list();

		expect(mockedCount).toHaveBeenCalledTimes(2);
		expect(service.unread).toBe(1);
	});

	it("keeps the read state it just changed while the write is in flight", async () => {
		const service = create();
		vi.mocked(hydrateNotifications).mockResolvedValueOnce(rows);
		await service.list();
		expect(service.unread).toBe(3);

		let release!: () => void;
		vi.mocked(updateNotificationSeen).mockReturnValueOnce(
			new Promise<void>((resolve) => (release = resolve))
		);

		const marking = service.setRead(unreadRow.uri, true);
		await vi.waitFor(() => expect(updateNotificationSeen).toHaveBeenCalled());
		expect(service.unread).toBe(2);

		vi.mocked(hydrateNotifications).mockResolvedValueOnce(rows);
		await service.list();

		expect(service.unread).toBe(2);
		expect(readOf(service, unreadRow.uri)).toBe(true);

		release();
		await marking;
	});

	it("ignores a snapshot that was already in flight when a write landed", async () => {
		const service = create();
		let resolveHydration!: (rows: NotificationSummary[]) => void;
		vi.mocked(hydrateNotifications).mockReturnValueOnce(
			new Promise<NotificationSummary[]>((resolve) => (resolveHydration = resolve))
		);

		const listing = service.list();
		await vi.waitFor(() => expect(hydrateNotifications).toHaveBeenCalled());

		vi.mocked(updateNotificationSeen).mockResolvedValueOnce(undefined);
		await service.setRead(unreadRow.uri, true);

		resolveHydration(rows);
		await listing;

		expect(service.unread).toBe(0);
		expect(readOf(service, unreadRow.uri)).toBe(true);
	});
});

describe("polling", () => {
	const alice = "did:plc:alice";
	const auth = { currentDid: alice, agent: { sub: alice } } as unknown as Auth;
	const mockedCount = vi.mocked(getUnreadCount);
	const page = Object.assign(new EventTarget(), { hidden: false });
	const show = (hidden: boolean) => {
		page.hidden = hidden;
		page.dispatchEvent(new Event("visibilitychange"));
	};
	const settle = () => vi.advanceTimersByTimeAsync(0);
	const running: Array<() => void> = [];
	const start = () => {
		const stop = createNotifications(
			auth,
			"https://notifs.example",
			"https://bobbin.example"
		).start();
		running.push(stop);
		return stop;
	};

	beforeEach(() => {
		vi.clearAllMocks();
		vi.useFakeTimers();
		vi.stubGlobal("document", page);
		page.hidden = false;
		mockedCount.mockResolvedValue({ count: 3 });
	});

	afterEach(() => {
		for (const stop of running.splice(0)) stop();
		vi.useRealTimers();
		vi.unstubAllGlobals();
	});

	it("asks for the count on mount and on every interval while visible", async () => {
		start();
		await settle();
		expect(mockedCount).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(30_000);
		expect(mockedCount).toHaveBeenCalledTimes(3);
	});

	it("stays quiet on mount and on the interval while the tab is hidden", async () => {
		page.hidden = true;
		start();

		await vi.advanceTimersByTimeAsync(60_000);
		expect(mockedCount).not.toHaveBeenCalled();
	});

	it("delays the wake poll even if an interval falls within the delay", async () => {
		page.hidden = true;
		start();
		await vi.advanceTimersByTimeAsync(14_000);

		show(false);
		await vi.advanceTimersByTimeAsync(2_499);
		expect(mockedCount).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(mockedCount).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(15_000);
		expect(mockedCount).toHaveBeenCalledTimes(2);

		show(true);
		await vi.advanceTimersByTimeAsync(60_000);
		expect(mockedCount).toHaveBeenCalledTimes(2);
	});

	it("cancels a pending wake when the tab is hidden again", async () => {
		page.hidden = true;
		start();
		const beforeWake = vi.getTimerCount();
		show(false);
		await vi.advanceTimersByTimeAsync(1_000);
		show(true);
		expect(vi.getTimerCount()).toBe(beforeWake);

		show(false);
		await vi.advanceTimersByTimeAsync(1_500);
		expect(mockedCount).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1_000);
		expect(mockedCount).toHaveBeenCalledTimes(1);
	});

	it("cancels a pending wake and stops reacting to visibility once stopped", async () => {
		page.hidden = true;
		const stop = start();
		show(false);
		stop();
		expect(vi.getTimerCount()).toBe(0);

		show(true);
		show(false);
		await vi.advanceTimersByTimeAsync(60_000);

		expect(mockedCount).not.toHaveBeenCalled();
	});
});

describe("retainRows", () => {
	const row = (uri: string, createdAt: string, read = false): NotificationSummary => ({
		uri,
		type: "followed",
		read,
		createdAt,
		actor: { did: "did:plc:actor", handle: "actor.test" }
	});

	it("keeps the rows a newer snapshot no longer carries, newest first", () => {
		const current = [
			row("b", "2026-01-01T02:00:00.000Z"),
			row("a", "2026-01-01T01:00:00.000Z")
		];
		const incoming = [row("c", "2026-01-01T03:00:00.000Z")];

		expect(retainRows(current, incoming).map((n) => n.uri)).toEqual(["c", "b", "a"]);
	});

	it("takes the incoming read state for a uri both snapshots carry", () => {
		const current = [row("a", "2026-01-01T01:00:00.000Z")];
		const incoming = [row("a", "2026-01-01T01:00:00.000Z", true)];

		expect(retainRows(current, incoming)[0].read).toBe(true);
	});
});
