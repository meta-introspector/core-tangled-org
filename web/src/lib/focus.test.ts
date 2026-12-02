import { beforeEach, describe, expect, it, vi } from "vitest";
import { goto } from "$app/navigation";
import { createFocus, focusQueue, onFocusItem } from "#lib/focus.svelte.ts";
import { createFixtureNotifications } from "#lib/notifications.svelte.ts";
import type { NotificationSummary } from "#lib/components/notifications/types.ts";

vi.mock("$app/navigation", () => ({ goto: vi.fn(async () => {}) }));
vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));

const row = (overrides: Partial<NotificationSummary>): NotificationSummary => ({
	uri: "at://mock/notif/0",
	type: "issue_created",
	read: false,
	createdAt: "2026-11-01T00:00:00Z",
	actor: { did: "did:plc:actor", handle: "actor.test" },
	repo: { ownerHandle: "owner.test", name: "repo" },
	subject: { kind: "issue", uri: "at://did:plc:owner/sh.tangled.repo.issue/1", number: "1" },
	...overrides
});

const oldest = row({ uri: "at://mock/oldest", createdAt: "2026-11-01T00:00:00Z" });
const middle = row({
	uri: "at://mock/middle",
	type: "pull_commented",
	createdAt: "2026-11-02T00:00:00Z",
	subject: { kind: "pull", uri: "at://did:plc:owner/sh.tangled.repo.pull/2", number: "2" }
});
const newest = row({
	uri: "at://mock/newest",
	createdAt: "2026-11-03T00:00:00Z",
	subject: { kind: "issue", uri: "at://did:plc:owner/sh.tangled.repo.issue/3", number: "3" }
});

describe("focusQueue", () => {
	it("orders unread work items oldest first", () => {
		expect(focusQueue([newest, oldest, middle]).map((item) => item.uri)).toEqual([
			oldest.uri,
			middle.uri,
			newest.uri
		]);
	});

	it("leaves out read items, ineligible types and items with no page to open", () => {
		const skipped = [
			row({ uri: "at://mock/read", read: true }),
			row({ uri: "at://mock/merged", type: "pull_merged" }),
			row({ uri: "at://mock/star", type: "repo_starred" }),
			row({ uri: "at://mock/nosubject", subject: undefined }),
			row({ uri: "at://mock/didrepo", repo: { ownerHandle: "x", name: "did:plc:repo" } })
		];
		expect(focusQueue([...skipped, oldest]).map((item) => item.uri)).toEqual([oldest.uri]);
	});
});

describe("onFocusItem", () => {
	it("matches the item's page and the pages under it", () => {
		expect(onFocusItem("/owner.test/repo/pulls/2", middle)).toBe(true);
		expect(onFocusItem("/owner.test/repo/pulls/2/round/1", middle)).toBe(true);
	});

	it("rejects other pages, including ones that share a number prefix", () => {
		expect(onFocusItem("/owner.test/repo/pulls/20", middle)).toBe(false);
		expect(onFocusItem("/notifications", middle)).toBe(false);
	});
});

describe("createFocus", () => {
	beforeEach(() => vi.mocked(goto).mockClear());

	it("opens the oldest item, then marks each one read as it moves on", async () => {
		const notifications = createFixtureNotifications([newest, middle, oldest]);
		const focus = createFocus(notifications, () => "did:plc:viewer");

		await focus.begin();
		expect(goto).toHaveBeenLastCalledWith("/owner.test/repo/issues/1");
		expect(focus.active).toBe(true);
		expect(focus.current?.uri).toBe(oldest.uri);
		expect(focus.remaining).toBe(2);

		await focus.next();
		expect(goto).toHaveBeenLastCalledWith("/owner.test/repo/pulls/2");
		expect(notifications.overlay([oldest])[0]!.read).toBe(true);
		expect(focus.remaining).toBe(1);

		await focus.next();
		await focus.next();
		expect(goto).toHaveBeenLastCalledWith("/notifications");
		expect(focus.active).toBe(false);
		expect(notifications.unread).toBe(0);
	});

	it("goes back to notifications when nothing is left to focus on", async () => {
		const focus = createFocus(createFixtureNotifications([]), () => "did:plc:viewer");
		await focus.begin();
		expect(goto).toHaveBeenLastCalledWith("/notifications");
		expect(focus.active).toBe(false);
	});
});
