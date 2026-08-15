import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { ReactionRecord } from "$lib/api/reaction";
import type { RecordView } from "$lib/api/records";

export const ORDERED_REACTION_KINDS = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"] as const;
export type ReactionKind = (typeof ORDERED_REACTION_KINDS)[number];

const KIND_SET = new Set<string>(ORDERED_REACTION_KINDS);

export interface ReactionGroup {
	kind: ReactionKind;
	count: number;
	users: string[];
	isReacted: boolean;
	viewerRkey?: string;
}

// this function groups flat reaction records by emoji. it keeps the order from
// ORDERED_REACTION_KINDS, and drops kinds with no reactions. handleOf turns a reactor's
// did into a display handle.
export function buildReactions(
	items: RecordView<ReactionRecord>[],
	viewerDid?: string,
	handleOf?: (did: string) => string
): ReactionGroup[] {
	const groups = new Map<ReactionKind, ReactionGroup>();

	for (const item of items) {
		const kind = item.value.reaction;
		if (!KIND_SET.has(kind)) continue;
		const did = didFromUri(item.uri);
		// SAFETY: bobbin only stores reactions whose kind the lexicon enumerates.
		const reactionKind = kind as ReactionKind;
		let group = groups.get(reactionKind);
		if (!group) {
			group = { kind: reactionKind, count: 0, users: [], isReacted: false };
			groups.set(reactionKind, group);
		}
		group.count++;
		group.users.push(handleOf ? handleOf(did) : did);
		if (viewerDid && did === viewerDid) {
			group.isReacted = true;
			group.viewerRkey = rkeyFromUri(item.uri);
		}
	}

	return ORDERED_REACTION_KINDS.filter((k) => groups.has(k)).map((k) => groups.get(k)!);
}

// adds an optimistic reaction to a group, before the server write completes
export function withViewerReaction(
	group: ReactionGroup,
	viewerHandle: string,
	rkey: string
): ReactionGroup {
	return {
		...group,
		count: group.count + 1,
		users: [...group.users, viewerHandle],
		isReacted: true,
		viewerRkey: rkey
	};
}

// removes an optimistic reaction from a group, before the server write completes
export function withoutViewerReaction(group: ReactionGroup, viewerHandle: string): ReactionGroup {
	// drop one occurrence of the viewer. the count never goes below zero.
	const idx = group.users.indexOf(viewerHandle);
	const users = idx === -1 ? group.users : group.users.filter((_, i) => i !== idx);
	return {
		...group,
		count: Math.max(0, group.count - 1),
		users,
		isReacted: false,
		viewerRkey: undefined
	};
}

// adds an optimistic reaction, for example one from the picker. it increases the count
// of the group with that kind, or puts in a new group when no group has that kind. the
// result keeps the standard emoji order.
export function upsertViewerReaction(
	groups: ReactionGroup[],
	kind: ReactionKind,
	viewerHandle: string,
	rkey: string
): ReactionGroup[] {
	const exists = groups.some((g) => g.kind === kind);
	const next = exists
		? groups.map((g) => (g.kind === kind ? withViewerReaction(g, viewerHandle, rkey) : g))
		: [...groups, { kind, count: 1, users: [viewerHandle], isReacted: true, viewerRkey: rkey }];
	return ORDERED_REACTION_KINDS.filter((k) => next.some((g) => g.kind === k)).map((k) =>
		next.find((g) => g.kind === k)!
	);
}
