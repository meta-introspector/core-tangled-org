import { isHandle, type Did, type Handle, type ResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { INVALID_HANDLE } from "#lib/api/identity.ts";
import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { cobRefOf, type CobRef } from "#lib/api/cob.ts";
import {
	react,
	unreact,
	type ReactionListPage,
	type ReactionRecord,
	type ViewerReaction
} from "#lib/api/reaction.ts";
import type { RecordView } from "#lib/api/records.ts";
import type { KnotOrigin } from "#lib/api/syntax.ts";
import { authorDidOf } from "#lib/api/uri.ts";
import { REACTION_AUTHOR_DOCS, REACTIONS, REACTOR_DOCS } from "#lib/api/descriptors.ts";
import { enrich, handleOf, reactionsOf, target, type Sidecar } from "#lib/api/enrich.ts";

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

export const isReactionKind = (kind: string): kind is ReactionKind => KIND_SET.has(kind);

const MAX_NAMES = 10;

export const reactorNames = (group: ReactionGroup) => {
	const shown = group.users.slice(0, MAX_NAMES).map((user) => user.handle);
	const more = group.count - shown.length;
	if (shown.length === 0) return `${group.count} ${group.count === 1 ? "person" : "people"}`;
	return more > 0 ? `${shown.join(", ")}, and ${more} more` : shown.join(", ");
};

export const loadReactors = (
	ctx: BobbinContext,
	subject: string
): Promise<Map<ReactionKind, Reactor[]>> =>
	enrich<ReactionListPage>(ctx, {
		xrpc: "org.tangled.feed.listReactions",
		params: { subject, order: "asc", limit: 100 },
		enrich: [target(REACTION_AUTHOR_DOCS, ["items[].uri", "items[].value.x-tngl-editor"])]
	})
		.then(({ output, data }) => reactorsByKind(output.items, data))
		.catch(() => new Map());

export const reactorsByKind = (
	items: RecordView<ReactionRecord>[],
	data: Sidecar
): Map<ReactionKind, Reactor[]> => {
	const reactors = new Map<ReactionKind, Reactor[]>();
	for (const item of items) {
		const kind = item.value.reaction;
		if (!isReactionKind(kind)) continue;
		const did = authorDidOf(item);
		const users = reactors.get(kind) ?? [];
		users.push({ did, handle: handleOf(data, did, REACTION_AUTHOR_DOCS) });
		reactors.set(kind, users);
	}
	return reactors;
};

export interface KnownReaction {
	kind: ReactionKind;
	did: string;
}

export interface ListedReactions {
	groups: ReactionGroup[];
	known: Map<string, KnownReaction>;
}

export const groupsOfReactions = (
	items: RecordView<ReactionRecord>[],
	data: Sidecar,
	viewerDid: string | undefined
): ListedReactions => {
	const known = new Map<string, KnownReaction>();
	const byKind = new Map<ReactionKind, ReactionGroup>();
	for (const item of items) {
		const kind = item.value.reaction;
		if (!isReactionKind(kind)) continue;
		const did = authorDidOf(item);
		known.set(item.uri, { kind, did });
		const group = byKind.get(kind) ?? { kind, count: 0, users: [], isReacted: false };
		group.count += 1;
		group.users.push({ did, handle: handleOf(data, did, REACTION_AUTHOR_DOCS) });
		if (did === viewerDid) {
			group.isReacted = true;
			group.viewerReaction = { uri: item.uri, cid: item.cid };
		}
		byKind.set(kind, group);
	}
	return {
		groups: ORDERED_REACTION_KINDS.flatMap((kind) => byKind.get(kind) ?? []),
		known
	};
};

const inOrder = (groups: ReactionGroup[]) =>
	ORDERED_REACTION_KINDS.flatMap((kind) => groups.filter((group) => group.kind === kind));

export const withReactionAdded = (
	groups: ReactionGroup[],
	kind: ReactionKind,
	reactor: string,
	viewer: Reactor | null,
	mine: ViewerReaction
): ReactionGroup[] => {
	if (viewer && reactor === viewer.did) {
		return reactedIn(groups, kind) ? groups : upsertViewerReaction(groups, kind, viewer, mine);
	}
	return groups.some((group) => group.kind === kind)
		? groups.map((group) =>
				group.kind === kind ? { ...group, count: group.count + 1 } : group
			)
		: inOrder([...groups, { kind, count: 1, users: [], isReacted: false }]);
};

export const withReactionRemoved = (
	groups: ReactionGroup[],
	kind: ReactionKind,
	reactor: string,
	viewerDid: string | undefined
): ReactionGroup[] => {
	if (reactor === viewerDid) {
		return reactedIn(groups, kind) ? removeViewerReaction(groups, kind, reactor) : groups;
	}
	return groups
		.map((group) =>
			group.kind === kind
				? {
						...group,
						count: Math.max(0, group.count - 1),
						users: group.users.filter((user) => user.did !== reactor)
					}
				: group
		)
		.filter((group) => group.count > 0);
};

export const reactionGroupsOf = (data: Sidecar, subjectUri: string): ReactionGroup[] =>
	reactionsOf(data, subjectUri, REACTIONS).flatMap((summary) => {
		const kind = summary.reaction;
		if (!isReactionKind(kind)) return [];
		return [
			{
				kind,
				count: summary.count,
				users: summary.reactors.map((did) => ({
					did,
					handle: handleOf(data, did, REACTOR_DOCS)
				})),
				isReacted: summary.viewer !== undefined,
				viewerReaction: summary.viewer && {
					uri: summary.viewer.uri,
					cid: summary.viewer.cid
				}
			}
		];
	});

// keeps the viewer state from groups in case the fetched list is older than their latest toggle
export const withReactors = (
	groups: ReactionGroup[],
	reactors: ReadonlyMap<ReactionKind, Reactor[]>,
	viewer: Reactor | null
): ReactionGroup[] =>
	groups.map((group) => {
		const others = (reactors.get(group.kind) ?? group.users).filter(
			(user) => user.did !== viewer?.did
		);
		return { ...group, users: group.isReacted && viewer ? [viewer, ...others] : others };
	});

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
