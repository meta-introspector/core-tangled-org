import type { CommitEvent } from "@atcute/jetstream";
import type { Did } from "@atcute/lexicons";
import { describe, expect, it } from "vitest";
import { LiveEvent } from "#lib/live/events.ts";

const REPO = "did:plc:repo";
const TICKET = `at://${REPO}/org.tangled.track.ticket/3lk`;

const message = (
	did: Did,
	collection: `${string}.${string}.${string}`,
	operation: CommitEvent["commit"]["operation"],
	record: Record<string, unknown> = {}
): CommitEvent => ({
	did,
	time_us: 1_700_000_000_000_000,
	kind: "commit",
	commit:
		operation === "delete"
			? { rev: "r", operation, collection, rkey: "3abc" }
			: { rev: "r", operation, collection, rkey: "3abc", cid: "bafy", record }
});

const event = (...args: Parameters<typeof message>) => LiveEvent.from(message(...args))!;

const dependencies = (...args: Parameters<typeof message>) =>
	event(...args).changeFor(REPO)?.dependencies ?? null;

describe("LiveEvent.from", () => {
	it("reads a commit for a followed collection", () => {
		const parsed = event("did:plc:alice", "org.tangled.feed.comment", "create", {
			subject: { uri: TICKET }
		});
		expect(parsed).toMatchObject({
			did: "did:plc:alice",
			timeUs: 1_700_000_000_000_000,
			collection: "org.tangled.feed.comment",
			operation: "create",
			cid: "bafy"
		});
		expect(parsed.uri).toBe("at://did:plc:alice/org.tangled.feed.comment/3abc");
		expect(parsed.subject).toBe(TICKET);
	});

	it("drops other collections and identity events", () => {
		expect(
			LiveEvent.from(message("did:plc:alice", "org.tangled.feed.star", "create"))
		).toBeNull();
		expect(
			LiveEvent.from({
				did: "did:plc:a",
				time_us: 1,
				kind: "identity",
				identity: { did: "did:plc:a", seq: 1, time: "2026-01-01T00:00:00Z" }
			})
		).toBeNull();
	});

	it("reads a delete without a cid or record", () => {
		const parsed = event(REPO, "org.tangled.feed.comment", "delete");
		expect(parsed.cid).toBeUndefined();
		expect(parsed.record).toBeUndefined();
	});
});

describe("LiveEvent.author", () => {
	it("prefers the editor a knot record names", () => {
		expect(
			event(REPO, "org.tangled.feed.reaction", "create", { "x-tngl-editor": "did:plc:bob" })
				.author
		).toBe("did:plc:bob");
		expect(event("did:plc:bob", "org.tangled.feed.reaction", "create", {}).author).toBe(
			"did:plc:bob"
		);
	});
});

describe("LiveEvent.changeFor", () => {
	it("refreshes counts, lists and the ticket page for the repo's own tickets", () => {
		expect(dependencies(REPO, "org.tangled.track.ticket", "update", {})).toEqual([
			"tangled:live:counts",
			"tangled:live:tickets",
			"tangled:issue:3abc",
			"tangled:pull:3abc"
		]);
		expect(dependencies("did:plc:other", "org.tangled.track.ticket", "create", {})).toBeNull();
	});

	it("points patches at their ticket", () => {
		expect(dependencies(REPO, "org.tangled.review.patch", "create", { ticket: "3lk" })).toEqual(
			["tangled:issue:3lk", "tangled:pull:3lk"]
		);
	});

	it("counts comments on the repo's tickets wherever they live", () => {
		expect(
			dependencies("did:plc:alice", "org.tangled.feed.comment", "create", {
				subject: { uri: TICKET }
			})
		).toEqual(["tangled:live:comments"]);
		expect(dependencies(REPO, "org.tangled.feed.comment", "delete")).toEqual([
			"tangled:live:comments"
		]);
		expect(
			dependencies("did:plc:alice", "org.tangled.feed.comment", "create", {
				subject: { uri: "at://did:plc:else/org.tangled.track.ticket/1" }
			})
		).toBeNull();
	});

	it("reloads git views when the repo's refs move", () => {
		expect(dependencies(REPO, "org.tangled.git.refs", "update", {})).toEqual([
			"tangled:live:refs"
		]);
		expect(dependencies("did:plc:other", "org.tangled.git.refs", "update", {})).toBeNull();
	});

	it("leaves reactions to the components showing them", () => {
		expect(
			dependencies(REPO, "org.tangled.feed.reaction", "create", { subject: { uri: TICKET } })
		).toBeNull();
	});
});
