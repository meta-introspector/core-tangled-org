import { describe, it, expect } from "vitest";
import { buildReactions, upsertViewerReaction, type ReactionGroup } from "./reactions";
import type { ReactionRecord, RecordView } from "$lib/api/records";

const record = (did: string, rkey: string, reaction: string): RecordView<ReactionRecord> =>
	({
		uri: `at://${did}/sh.tangled.feed.reaction/${rkey}`,
		cid: "bafyfake",
		value: {
			$type: "sh.tangled.feed.reaction",
			subject: "at://did:plc:subject/sh.tangled.repo.issue/1",
			reaction,
			createdAt: "2026-01-01T00:00:00.000Z"
		}
	}) as unknown as RecordView<ReactionRecord>;

describe("buildReactions", () => {
	it("keeps an emoji that is not one of the defaults", () => {
		const groups = buildReactions([record("did:plc:a", "1", "🐱")]);
		expect(groups).toEqual([
			expect.objectContaining({ kind: "🐱", count: 1, users: ["did:plc:a"] })
		]);
	});

	it("drops a record whose reaction is not an emoji", () => {
		const groups = buildReactions([
			record("did:plc:a", "1", "lgtm"),
			record("did:plc:b", "2", "👍"),
			record("did:plc:c", "3", "1"),
			record("did:plc:d", "4", "👍 nice")
		]);
		expect(groups.map((group) => group.kind)).toEqual(["👍"]);
	});

	it("merges the two spellings of the same emoji into one group", () => {
		const groups = buildReactions([
			record("did:plc:a", "1", "👍"),
			record("did:plc:b", "2", "👍️")
		]);
		expect(groups).toHaveLength(1);
		expect(groups[0]).toEqual(expect.objectContaining({ kind: "👍", count: 2 }));
	});

	it("puts the defaults first, then sorts the rest by count", () => {
		const groups = buildReactions([
			record("did:plc:a", "1", "🐱"),
			record("did:plc:b", "2", "🐱"),
			record("did:plc:c", "3", "🦀"),
			record("did:plc:d", "4", "🎉"),
			record("did:plc:e", "5", "👍")
		]);
		expect(groups.map((group) => group.kind)).toEqual(["👍", "🎉", "🐱", "🦀"]);
	});

	it("marks the viewer's own reaction and keeps its rkey", () => {
		const groups = buildReactions(
			[record("did:plc:a", "aaa", "🚀"), record("did:plc:me", "bbb", "🚀")],
			"did:plc:me"
		);
		expect(groups[0]).toEqual(
			expect.objectContaining({ kind: "🚀", count: 2, isReacted: true, viewerRkey: "bbb" })
		);
	});
});

describe("upsertViewerReaction", () => {
	const existing: ReactionGroup[] = [
		{ kind: "👍", count: 2, users: ["a", "b"], isReacted: false }
	];

	it("appends a kind nobody used yet", () => {
		const next = upsertViewerReaction(existing, "🦀", "me", "rkey1");
		expect(next.map((group) => group.kind)).toEqual(["👍", "🦀"]);
		expect(next[1]).toEqual(
			expect.objectContaining({
				count: 1,
				users: ["me"],
				isReacted: true,
				viewerRkey: "rkey1"
			})
		);
	});

	it("bumps a kind that is already there", () => {
		const next = upsertViewerReaction(existing, "👍", "me", "rkey1");
		expect(next).toHaveLength(1);
		expect(next[0]).toEqual(
			expect.objectContaining({ count: 3, isReacted: true, viewerRkey: "rkey1" })
		);
	});

	it("normalizes before it compares, so a variant spelling bumps the same group", () => {
		const next = upsertViewerReaction(existing, "👍️", "me", "rkey1");
		expect(next).toHaveLength(1);
		expect(next[0].count).toBe(3);
	});
});
