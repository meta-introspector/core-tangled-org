import { authorDidOf } from "#lib/api/uri.ts";
import type { ReactionRecord, ViewerReaction } from "#lib/api/reaction.ts";
import type { RecordView } from "#lib/api/records.ts";

export const ORDERED_REACTION_KINDS = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"] as const;
export type ReactionKind = (typeof ORDERED_REACTION_KINDS)[number];

const KIND_SET = new Set<string>(ORDERED_REACTION_KINDS);

export interface Reactor {
	did: string;
	handle: string;
}

export interface ReactionGroup {
	kind: ReactionKind;
	count: number;
	users: Reactor[];
	isReacted: boolean;
	viewerReaction?: ViewerReaction;
}

// groups flat reaction records by emoji, keeping OrderedReactionKinds order and
// dropping kinds nobody used. handleOf resolves a reactor did to a display handle.
export function buildReactions(
	items: RecordView<ReactionRecord>[],
	viewerDid?: string,
	handleOf?: (did: string) => string
): ReactionGroup[] {
	const groups = new Map<ReactionKind, ReactionGroup>();

	for (const item of items) {
		const kind = item.value.reaction;
		if (!KIND_SET.has(kind)) continue;
		const did = authorDidOf(item);
		let group = groups.get(kind as ReactionKind);
		if (!group) {
			group = { kind: kind as ReactionKind, count: 0, users: [], isReacted: false };
			groups.set(kind as ReactionKind, group);
		}
		group.count++;
		group.users.push({ did, handle: handleOf ? handleOf(did) : did });
		if (viewerDid && did === viewerDid) {
			group.isReacted = true;
			group.viewerReaction = { uri: item.uri, cid: item.cid };
		}
	}

	return ORDERED_REACTION_KINDS.filter((k) => groups.has(k)).map((k) => groups.get(k)!);
}

export const viewerReactions = (groups: ReactionGroup[]): Map<ReactionKind, ViewerReaction> =>
	new Map(
		groups.flatMap((g) =>
			g.isReacted && g.viewerReaction ? [[g.kind, g.viewerReaction] as const] : []
		)
	);

// optimistic addition for a reaction group
export function withViewerReaction(
	group: ReactionGroup,
	viewer: Reactor,
	mine: ViewerReaction
): ReactionGroup {
	return {
		...group,
		count: group.count + 1,
		users: [...group.users, { did: viewer.did, handle: viewer.handle }],
		isReacted: true,
		viewerReaction: mine
	};
}

// optimistic removal for a reaction group
export function withoutViewerReaction(group: ReactionGroup, viewerDid: string): ReactionGroup {
	// drop one occurrence of the viewer; count never dips below zero
	const idx = group.users.findIndex((user) => user.did === viewerDid);
	const users = idx === -1 ? group.users : group.users.filter((_, i) => i !== idx);
	return {
		...group,
		count: Math.max(0, group.count - 1),
		users,
		isReacted: false,
		viewerReaction: undefined
	};
}

// optimistic add of a fresh reaction (e.g. from the picker): bumps the group if the
// kind is already present, otherwise inserts a new one, keeping canonical emoji order.
export function upsertViewerReaction(
	groups: ReactionGroup[],
	kind: ReactionKind,
	viewer: Reactor,
	mine: ViewerReaction
): ReactionGroup[] {
	const exists = groups.some((g) => g.kind === kind);
	const next = exists
		? groups.map((g) => (g.kind === kind ? withViewerReaction(g, viewer, mine) : g))
		: [
				...groups,
				{
					kind,
					count: 1,
					users: [{ did: viewer.did, handle: viewer.handle }],
					isReacted: true,
					viewerReaction: mine
				}
			];
	return ORDERED_REACTION_KINDS.filter((k) => next.some((g) => g.kind === k)).map((k) =>
		next.find((g) => g.kind === k)!
	);
}
