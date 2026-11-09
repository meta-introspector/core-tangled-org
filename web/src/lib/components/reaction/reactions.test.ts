import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { describe, expect, it, vi } from "vitest";
import { react, unreact, type ReactionRecord } from "#lib/api/reaction.ts";
import type { RecordView } from "#lib/api/records.ts";
import { atUriOf, cidOf } from "#lib/api/syntax.ts";
import {
	applyHeldReactions,
	groupsOfReactions,
	holdReactions,
	pruneHeldReactions,
	reactionGroupsOf,
	reactorsByKind,
	toggleReaction,
	withReactionAdded,
	withReactionRemoved,
	withReactors,
	type ReactionGroup,
	type Reactor
} from "#lib/components/reaction/reactions.ts";

vi.mock("#lib/api/reaction.ts", () => ({ react: vi.fn(), unreact: vi.fn() }));

const reaction = (rkey: string, editor: string, kind = "👍"): RecordView<ReactionRecord> => ({
	uri: `at://did:plc:barnacle/org.tangled.feed.reaction/${rkey}`,
	cid: `bafy${rkey}`,
	value: {
		$type: "org.tangled.feed.reaction",
		subject: { uri: "at://did:plc:barnacle/org.tangled.track.ticket/3lk", cid: "bafyticket" },
		reaction: kind,
		createdAt: "2026-01-01T00:00:00Z",
		"x-tngl-editor": editor
	} as ReactionRecord
});

describe("reactionGroupsOf", () => {
	it("reads exact counts, the reactors' handles, and the viewer's own from the sidecar", () => {
		const comment = "at://did:plc:barnacle/org.tangled.feed.comment/3c1";
		const source = "org.tangled.feed.reaction:subject";
		const mine = { uri: "at://did:plc:barnacle/org.tangled.feed.reaction/3r1", cid: "bafyr1" };
		const data = {
			[comment]: {
				[source]: {
					"org.tangled.query.enrichResponse#reactions": {
						reactions: [
							{ reaction: "🦀", count: 3, reactors: ["did:plc:limpet"] },
							{
								reaction: "🎉",
								count: 40,
								reactors: ["did:plc:mussel", "did:plc:limpet"],
								viewer: mine
							}
						]
					}
				}
			},
			"did:plc:mussel": {
				[source]: { "blue.microcosm.identity.resolveMiniDoc": { handle: "mussel.test" } }
			}
		};

		expect(reactionGroupsOf(data, comment)).toEqual([
			{
				kind: "🎉",
				count: 40,
				users: [
					{ did: "did:plc:mussel", handle: "mussel.test" },
					{ did: "did:plc:limpet", handle: "handle.invalid" }
				],
				isReacted: true,
				viewerReaction: mine
			}
		]);
	});
});

describe("withReactors", () => {
	it("keeps the viewer as the groups say when the loaded list disagrees", () => {
		const viewer: Reactor = { did: "did:plc:mussel" as Reactor["did"], handle: "mussel.test" };
		const limpet: Reactor = { did: "did:plc:limpet" as Reactor["did"], handle: "limpet.test" };
		const groups: ReactionGroup[] = [
			{ kind: "👍", count: 2, users: [viewer], isReacted: true },
			{ kind: "🎉", count: 1, users: [], isReacted: false }
		];
		const loaded = new Map<ReactionGroup["kind"], Reactor[]>([
			["👍", [limpet]],
			["🎉", [viewer]]
		]);

		const out = withReactors(groups, loaded, viewer);
		expect(out.map((group) => group.users.map((user) => user.did))).toEqual([
			["did:plc:mussel", "did:plc:limpet"],
			[]
		]);
	});
});

describe("reactorsByKind on knot-hosted reactions", () => {
	it("names each writer from x-tngl-editor, not the repo in the uri", () => {
		const reactors = reactorsByKind(
			[
				reaction("3aa", "did:plc:limpet"),
				reaction("3ab", "did:plc:mussel", "🎉"),
				reaction("3ac", "did:plc:mussel")
			],
			{}
		);

		expect([...reactors].map(([kind, users]) => [kind, users.map((user) => user.did)])).toEqual(
			[
				["👍", ["did:plc:limpet", "did:plc:mussel"]],
				["🎉", ["did:plc:mussel"]]
			]
		);
	});
});

describe("toggleReaction", () => {
	const agent = {} as OAuthUserAgent;
	const viewer = { did: "did:plc:mussel", handle: "mussel.test" } satisfies Reactor;
	const subject = {
		uri: "at://did:plc:barnacle/org.tangled.track.ticket/3lk",
		cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
	};
	const written = {
		uri: atUriOf("at://did:plc:mussel/org.tangled.feed.reaction/3new"),
		cid: cidOf("bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e")
	};
	const others: ReactionGroup = {
		kind: "👍",
		count: 1,
		users: [{ did: "did:plc:limpet", handle: "limpet.test" }],
		isReacted: false
	};
	const mine = { uri: "at://did:plc:mussel/org.tangled.feed.reaction/3old", cid: "bafyold" };
	const reacted: ReactionGroup = {
		kind: "👍",
		count: 2,
		users: [...others.users, viewer],
		isReacted: true,
		viewerReaction: mine
	};

	const run = (kind: ReactionGroup["kind"], start: ReactionGroup[]) => {
		let groups = start;
		const done = toggleReaction({
			agent,
			subject,
			kind,
			viewer,
			bobbin: null,
			groups: () => groups,
			commit: (next) => (groups = next)
		});
		return { done, groups: () => groups };
	};

	it("shows a new reaction before the write settles and keeps the written record", async () => {
		let settle!: (value: typeof written) => void;
		vi.mocked(react).mockReturnValueOnce(new Promise((resolve) => (settle = resolve)));

		const flow = run("👍", [others]);

		expect(flow.groups()[0]).toMatchObject({ count: 2, isReacted: true });
		settle(written);
		await flow.done;
		expect(flow.groups()[0].viewerReaction).toEqual(written);
	});

	it("takes a reaction back before the write settles", async () => {
		let settle!: () => void;
		vi.mocked(unreact).mockReturnValueOnce(new Promise((resolve) => (settle = resolve)));

		const flow = run("👍", [reacted]);

		expect(flow.groups()[0]).toMatchObject({ count: 1, isReacted: false });
		settle();
		await flow.done;
		expect(flow.groups()).toHaveLength(1);
	});

	it("drops a kind nobody else used once the viewer takes it back", async () => {
		vi.mocked(unreact).mockResolvedValueOnce();

		const flow = run("👍", [{ ...reacted, count: 1, users: [viewer] }]);
		await flow.done;

		expect(flow.groups()).toEqual([]);
	});

	it("puts things back when adding fails", async () => {
		vi.mocked(react).mockRejectedValueOnce(new Error("offline"));

		const flow = run("👍", [others]);

		await expect(flow.done).rejects.toThrow("offline");
		expect(flow.groups()).toEqual([others]);
	});

	it("puts things back when taking back fails", async () => {
		vi.mocked(unreact).mockRejectedValueOnce(new Error("offline"));

		const flow = run("👍", [reacted]);

		await expect(flow.done).rejects.toThrow("offline");
		expect(flow.groups()).toEqual([reacted]);
	});
});

describe("keeping the viewer's reactions over an older loaded list", () => {
	const viewer = { did: "did:plc:mussel", handle: "mussel.test" } satisfies Reactor;
	const mine = { uri: "at://did:plc:mussel/org.tangled.feed.reaction/3new", cid: "bafynew" };
	const group = (kind: ReactionGroup["kind"], reactedBy: boolean): ReactionGroup => ({
		kind,
		count: reactedBy ? 2 : 1,
		users: [{ did: "did:plc:limpet", handle: "limpet.test" }, ...(reactedBy ? [viewer] : [])],
		isReacted: reactedBy,
		viewerReaction: reactedBy ? mine : undefined
	});

	it("re-applies a reaction the loaded list has not seen yet", () => {
		const loaded = [group("👍", false)];
		const held = holdReactions({}, loaded, [group("👍", true)]);

		const shown = applyHeldReactions(loaded, held, viewer);

		expect(shown[0]).toMatchObject({ count: 2, isReacted: true, viewerReaction: mine });
	});

	it("re-applies a reaction on a kind the loaded list does not have", () => {
		const held = holdReactions({}, [], [group("🎉", true)]);

		const shown = applyHeldReactions([group("👍", false)], held, viewer);

		expect(shown.map((g) => g.kind)).toEqual(["👍", "🎉"]);
	});

	it("keeps a reaction taken back while the loaded list still has it", () => {
		const loaded = [group("👍", true)];
		const held = holdReactions({}, loaded, [group("👍", false)]);

		const shown = applyHeldReactions(loaded, held, viewer);

		expect(shown[0]).toMatchObject({ count: 1, isReacted: false });
	});

	it("drops a kind once the loaded list agrees about it", () => {
		const held = holdReactions({}, [group("👍", false)], [group("👍", true)]);

		expect(pruneHeldReactions([group("👍", true)], held)).toEqual({});
		expect(pruneHeldReactions([group("👍", false)], held)).toEqual(held);
	});

	it("does not touch kinds the viewer did not change", () => {
		const held = holdReactions({}, [group("👍", false)], [group("👍", true)]);
		const loaded = [group("👍", false), group("❤️", true)];

		const shown = applyHeldReactions(loaded, held, viewer);

		expect(shown.find((g) => g.kind === "❤️")).toEqual(loaded[1]);
	});

	it("holds nothing for a failed write that was rolled back", () => {
		const loaded = [group("👍", false)];
		const added = holdReactions({}, loaded, [group("👍", true)]);
		const held = holdReactions(added, [group("👍", true)], loaded);

		expect(pruneHeldReactions(loaded, held)).toEqual({});
	});
});

describe("live reactions", () => {
	const viewer: Reactor = {
		did: "did:plc:me" as Reactor["did"],
		handle: "me.test" as Reactor["handle"]
	};
	const mine = { uri: "at://did:plc:me/org.tangled.feed.reaction/3m", cid: "bafym" };
	const thumbs: ReactionGroup = { kind: "👍", count: 1, users: [], isReacted: false };

	it("counts someone else's reaction and keeps the canonical order", () => {
		expect(withReactionAdded([], "🎉", "did:plc:bob", viewer, mine)).toEqual([
			{ kind: "🎉", count: 1, users: [], isReacted: false }
		]);
		expect(
			withReactionAdded([{ ...thumbs, kind: "🎉" }], "👍", "did:plc:bob", viewer, mine).map(
				(group) => group.kind
			)
		).toEqual(["👍", "🎉"]);
		expect(withReactionAdded([thumbs], "👍", "did:plc:bob", viewer, mine)[0].count).toBe(2);
	});

	it("marks the viewer's own reaction from another tab once", () => {
		const once = withReactionAdded([thumbs], "👍", viewer.did, viewer, mine);
		expect(once[0]).toMatchObject({ count: 2, isReacted: true, viewerReaction: mine });
		expect(withReactionAdded(once, "👍", viewer.did, viewer, mine)).toBe(once);
	});

	it("takes a reaction back and drops empty groups", () => {
		expect(withReactionRemoved([thumbs], "👍", "did:plc:bob", viewer.did)).toEqual([]);
		const reacted = withReactionAdded([thumbs], "👍", viewer.did, viewer, mine);
		expect(withReactionRemoved(reacted, "👍", viewer.did, viewer.did)[0]).toMatchObject({
			count: 1,
			isReacted: false
		});
	});

	it("rebuilds groups from a listing with the viewer's own", () => {
		const { groups, known } = groupsOfReactions(
			[
				reaction("1", "did:plc:bob"),
				reaction("2", "did:plc:me", "🎉"),
				reaction("3", "did:plc:al")
			],
			{},
			"did:plc:me"
		);
		expect(groups.map(({ kind, count, isReacted }) => ({ kind, count, isReacted }))).toEqual([
			{ kind: "👍", count: 2, isReacted: false },
			{ kind: "🎉", count: 1, isReacted: true }
		]);
		expect(known.get("at://did:plc:barnacle/org.tangled.feed.reaction/2")).toEqual({
			kind: "🎉",
			did: "did:plc:me"
		});
	});
});
