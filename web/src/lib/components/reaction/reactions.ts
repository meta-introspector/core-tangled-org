import { isHandle, type Did, type Handle, type ResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { INVALID_HANDLE } from "#lib/api/identity.ts";
import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { cobRefOf, type CobRef } from "#lib/api/cob.ts";
import { react, unreact, type ReactionRecord, type ViewerReaction } from "#lib/api/reaction.ts";
import type { RecordView } from "#lib/api/records.ts";
import type { KnotOrigin } from "#lib/api/syntax.ts";
import { authorDidOf } from "#lib/api/uri.ts";

export const ORDERED_REACTION_KINDS = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"] as const;
export type ReactionKind = (typeof ORDERED_REACTION_KINDS)[number];

const KIND_SET = new Set<string>(ORDERED_REACTION_KINDS);

export interface Reactor {
	did: Did;
	handle: Handle;
}

export const reactorOf = (user: { did: Did; handle: string }): Reactor => ({
	did: user.did,
	handle: isHandle(user.handle) ? user.handle : INVALID_HANDLE
});

export interface ReactionGroup {
	kind: ReactionKind;
	count: number;
	users: Reactor[];
	isReacted: boolean;
	viewerReaction?: ViewerReaction;
}

const MAX_NAMES = 10;

export const reactorNames = (group: ReactionGroup) => {
	const shown = group.users.slice(0, MAX_NAMES).map((user) => user.handle);
	const more = group.count - shown.length;
	return more > 0 ? `${shown.join(", ")}, and ${more} more` : shown.join(", ");
};

// groups flat reaction records by emoji, keeping OrderedReactionKinds order and
// dropping kinds nobody used. handleOf resolves a reactor did to a display handle.
export function buildReactions(
	items: RecordView<ReactionRecord>[],
	viewerDid?: string,
	handleOf?: (did: string) => Handle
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
		group.users.push({ did, handle: handleOf ? handleOf(did) : INVALID_HANDLE });
		if (viewerDid && did === viewerDid) {
			group.isReacted = true;
			group.viewerReaction = { uri: item.uri, cid: item.cid };
		}
	}

	return ORDERED_REACTION_KINDS.filter((k) => groups.has(k)).map((k) => groups.get(k)!);
}

// optimistic addition for a reaction group
export function withViewerReaction(
	group: ReactionGroup,
	viewer: Reactor,
	mine?: ViewerReaction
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
	mine?: ViewerReaction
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

// the viewer's own reactions kept over a loaded list that may be older than their last click
export type HeldReactions = Partial<
	Record<ReactionKind, { reacted: boolean; mine?: ViewerReaction }>
>;

const reactedIn = (groups: ReactionGroup[], kind: ReactionKind) =>
	groups.find((g) => g.kind === kind)?.isReacted ?? false;

// remembers the kinds the viewer changed between what was shown and what is committed
export function holdReactions(
	held: HeldReactions,
	shown: ReactionGroup[],
	next: ReactionGroup[]
): HeldReactions {
	const out = { ...held };
	for (const kind of ORDERED_REACTION_KINDS) {
		const was = shown.find((g) => g.kind === kind);
		const now = next.find((g) => g.kind === kind);
		if (
			(was?.isReacted ?? false) !== (now?.isReacted ?? false) ||
			was?.viewerReaction?.uri !== now?.viewerReaction?.uri
		) {
			out[kind] = { reacted: now?.isReacted ?? false, mine: now?.viewerReaction };
		}
	}
	return out;
}

export function applyHeldReactions(
	loaded: ReactionGroup[],
	held: HeldReactions,
	viewer: Reactor
): ReactionGroup[] {
	let out = loaded;
	for (const kind of ORDERED_REACTION_KINDS) {
		const mark = held[kind];
		if (!mark || mark.reacted === reactedIn(loaded, kind)) continue;
		out = mark.reacted
			? upsertViewerReaction(out, kind, viewer, mark.mine)
			: removeViewerReaction(out, kind, viewer.did);
	}
	return out;
}

export function pruneHeldReactions(loaded: ReactionGroup[], held: HeldReactions): HeldReactions {
	const out: HeldReactions = {};
	for (const kind of ORDERED_REACTION_KINDS) {
		const mark = held[kind];
		if (mark && mark.reacted !== reactedIn(loaded, kind)) out[kind] = mark;
	}
	return out;
}

export const removeViewerReaction = (
	groups: ReactionGroup[],
	kind: ReactionKind,
	viewerDid: string
): ReactionGroup[] =>
	groups
		.map((g) => (g.kind === kind ? withoutViewerReaction(g, viewerDid) : g))
		.filter((g) => g.count > 0);

interface ToggleReaction {
	agent: OAuthUserAgent;
	knot?: KnotOrigin;
	subject: { uri: string; cid?: string };
	kind: ReactionKind;
	viewer: { did: Did; handle: string };
	bobbin: BobbinContext | null;
	groups: () => ReactionGroup[];
	commit: (next: ReactionGroup[]) => void;
}

// commits the change before the write and puts it back if the write throws
export async function toggleReaction({
	agent,
	knot,
	subject,
	kind,
	viewer,
	bobbin,
	groups,
	commit
}: ToggleReaction): Promise<void> {
	const existing = groups().find((g) => g.kind === kind)?.viewerReaction;
	if (existing) {
		commit(removeViewerReaction(groups(), kind, viewer.did));
		try {
			await unreact(agent, knot, existing);
		} catch (cause) {
			commit(upsertViewerReaction(groups(), kind, reactorOf(viewer), existing));
			throw cause;
		}
		if (bobbin) {
			awaitDeletedRecord(bobbin, existing.uri as ResourceUri).catch((cause) =>
				console.error("failed to wait for unreaction index", cause)
			);
		}
		return;
	}

	const ref = cobRefOf(subject);
	commit(upsertViewerReaction(groups(), kind, reactorOf(viewer)));
	let mine: CobRef;
	try {
		mine = await react(agent, knot, ref, kind);
	} catch (cause) {
		commit(removeViewerReaction(groups(), kind, viewer.did));
		throw cause;
	}
	commit(groups().map((g) => (g.kind === kind ? { ...g, viewerReaction: mine } : g)));
	if (bobbin) {
		// todo: needs a design pass for surfacing index wait failures
		awaitIndexedOrSaved(bobbin, mine).catch((cause) =>
			console.error("failed to wait for reaction index", cause)
		);
	}
}
