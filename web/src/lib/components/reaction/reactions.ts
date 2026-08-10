import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { ReactionRecord } from "$lib/api/reaction";
import type { RecordView } from "$lib/api/records";
import { isEmoji, normalizeEmoji } from "$lib/emoji/emoji";
import type { ReactionRecord, RecordView } from "$lib/api/records";

/** What the picker offers before it knows anything about the viewer. */
export const DEFAULT_REACTION_KINDS = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"] as const;

export type ReactionKind = string;

const DEFAULT_ORDER = new Map<string, number>(DEFAULT_REACTION_KINDS.map((kind, i) => [kind, i]));

export interface ReactionGroup {
	kind: ReactionKind;
	count: number;
	users: string[];
	isReacted: boolean;
	viewerRkey?: string;
}

/** The defaults keep their familiar order at the head of the bar, and everything else sorts by
 *  how many people used it. `seen` breaks the remaining ties by first appearance, so the bar
 *  does not reshuffle as counts move around. */
export function sortReactionGroups(
	groups: ReactionGroup[],
	seen?: Map<ReactionKind, number>
): ReactionGroup[] {
	const order = seen ?? new Map(groups.map((group, i) => [group.kind, i]));
	return [...groups].sort((a, b) => {
		const rankA = DEFAULT_ORDER.get(a.kind) ?? Infinity;
		const rankB = DEFAULT_ORDER.get(b.kind) ?? Infinity;
		if (rankA !== rankB) return rankA - rankB;
		if (a.count !== b.count) return b.count - a.count;
		return (order.get(a.kind) ?? 0) - (order.get(b.kind) ?? 0);
	});
}

// groups flat reaction records by emoji. handleOf resolves a reactor did to a display handle.
export function buildReactions(
	items: RecordView<ReactionRecord>[],
	viewerDid?: string,
	handleOf?: (did: string) => string
): ReactionGroup[] {
	const groups = new Map<ReactionKind, ReactionGroup>();

	for (const item of items) {
		const raw: unknown = item.value.reaction;
		// a record's reaction is whatever its author put there, so anything that is not one
		// emoji stops here rather than rendering as a stray word in the bar
		if (!isEmoji(raw)) continue;
		const kind = normalizeEmoji(raw as string);
		const did = didFromUri(item.uri);
		let group = groups.get(kind);
		if (!group) {
			group = { kind, count: 0, users: [], isReacted: false };
			groups.set(kind, group);
		}
		group.count++;
		group.users.push(handleOf ? handleOf(did) : did);
		if (viewerDid && did === viewerDid) {
			group.isReacted = true;
			group.viewerRkey = rkeyFromUri(item.uri);
		}
	}

	const seen = new Map([...groups.keys()].map((kind, i) => [kind, i]));
	return sortReactionGroups([...groups.values()], seen);
}

// optimistic addition for a reaction group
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

// optimistic removal for a reaction group
export function withoutViewerReaction(group: ReactionGroup, viewerHandle: string): ReactionGroup {
	// drop one occurrence of the viewer; count never dips below zero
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

// optimistic add of a fresh reaction (e.g. from the picker): bumps the group if the kind is
// already there, otherwise appends a new one.
export function upsertViewerReaction(
	groups: ReactionGroup[],
	kind: ReactionKind,
	viewerHandle: string,
	rkey: string
): ReactionGroup[] {
	const wanted = normalizeEmoji(kind);
	const seen = new Map(groups.map((group, i) => [group.kind, i]));
	const exists = groups.some((group) => group.kind === wanted);
	const next = exists
		? groups.map((group) =>
				group.kind === wanted ? withViewerReaction(group, viewerHandle, rkey) : group
			)
		: [
				...groups,
				{ kind: wanted, count: 1, users: [viewerHandle], isReacted: true, viewerRkey: rkey }
			];
	if (!exists) seen.set(wanted, seen.size);
	return sortReactionGroups(next, seen);
}
