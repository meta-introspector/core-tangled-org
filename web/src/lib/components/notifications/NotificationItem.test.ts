import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import NotificationItem from "#lib/components/notifications/NotificationItem.svelte";
import { notifications } from "#lib/components/notifications/mock.ts";
import type { NotificationSummary } from "#lib/components/notifications/types.ts";

const rowOf = (type: NotificationSummary["type"]): NotificationSummary => {
	const found = notifications.find((notification) => notification.type === type);
	if (!found) throw new Error(`no ${type} fixture to render`);
	return found;
};

const markup = (notification: NotificationSummary): string =>
	render(NotificationItem, { props: { notification, onToggleRead: () => {} } }).body;

const insideTheLink = (html: string): string => {
	const open = html.indexOf("<a ");
	const close = html.indexOf("</a>", open);
	if (open < 0 || close < 0) throw new Error("the row rendered no link");
	return html.slice(open, close);
};

describe("a notification row", () => {
	it("no control sits inside the link, since anchors can't wrap buttons", () => {
		const html = markup(rowOf("pull_merged"));

		expect(insideTheLink(html)).not.toContain("<button");
		expect(html.split("<a ")).toHaveLength(2);
	});

	it("its title is the row link, with no overlay over the row's selectable text", () => {
		const html = markup(rowOf("user_mentioned"));

		expect(insideTheLink(html)).toContain("data-row-link");
		expect(html).not.toContain("after:inset-0");
	});

	it("keeps its read toggle in the layout, faded in on hover or focus", () => {
		const html = markup(rowOf("pull_merged"));
		const toggle = html.slice(
			html.indexOf("<button"),
			html.indexOf(">", html.indexOf("<button"))
		);

		expect(toggle).not.toMatch(/[\s"]hidden[\s"]/);
		expect(toggle).toContain("group-focus-within/notification:opacity-100");
	});

	it("keeps just its read toggle", () => {
		expect(markup(rowOf("pull_merged")).split("<button")).toHaveLength(2);
	});
});
