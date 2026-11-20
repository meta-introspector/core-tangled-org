import { describe, expect, it } from "vitest";
import { cookiePullPanels } from "#lib/components/repo/pulls/pullPanels.ts";

const cookies = (stored: Record<string, string>) => ({
	get: (name: string) => stored[name]
});

describe("cookiePullPanels", () => {
	it("opens the discussion and closes the tree by default", () => {
		expect(cookiePullPanels(cookies({}))).toEqual({
			treeOpen: false,
			discussionOpen: true,
			stickyBar: true
		});
	});

	it("reads the stored panel states", () => {
		expect(
			cookiePullPanels(
				cookies({
					"tangled.pullTreeOpen": "true",
					"tangled.pullDiscussionOpen": "false",
					"tangled.pullStickyBar": "false"
				})
			)
		).toEqual({ treeOpen: true, discussionOpen: false, stickyBar: false });
	});

	it("falls back when a value is not a boolean", () => {
		expect(
			cookiePullPanels(
				cookies({
					"tangled.pullTreeOpen": "1",
					"tangled.pullDiscussionOpen": "yes",
					"tangled.pullStickyBar": "no"
				})
			)
		).toEqual({ treeOpen: false, discussionOpen: true, stickyBar: true });
	});
});
