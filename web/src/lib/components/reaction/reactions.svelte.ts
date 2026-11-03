import {
	applyHeldReactions,
	holdReactions,
	pruneHeldReactions,
	reactorOf,
	type HeldReactions,
	type ReactionGroup
} from "#lib/components/reaction/reactions.ts";
import type { Did } from "@atcute/lexicons/syntax";

interface OptimisticReactionsOptions {
	// undefined for a subject this owner no longer shows, which drops what was held for it
	loaded: (subjectUri: string) => ReactionGroup[] | undefined;
	viewer: () => { did: Did; handle: string } | null;
}

// a stale copy of the list arriving after a click must not undo it, like the bound in createOptimisticCount
export const createOptimisticReactions = ({ loaded, viewer }: OptimisticReactionsOptions) => {
	let held = $state<Record<string, HeldReactions>>({});

	const of = (subjectUri: string): ReactionGroup[] => {
		const base = loaded(subjectUri) ?? [];
		const raw = viewer();
		const mine = held[subjectUri];
		return mine && raw ? applyHeldReactions(base, mine, reactorOf(raw)) : base;
	};

	$effect(() => {
		const next: Record<string, HeldReactions> = {};
		for (const [subjectUri, mine] of Object.entries(held)) {
			const base = loaded(subjectUri);
			const kept = base ? pruneHeldReactions(base, mine) : {};
			if (Object.keys(kept).length) next[subjectUri] = kept;
		}
		const same =
			Object.keys(next).length === Object.keys(held).length &&
			Object.entries(next).every(
				([uri, kept]) => Object.keys(kept).length === Object.keys(held[uri]).length
			);
		if (!same) held = next;
	});

	const set = (subjectUri: string, next: ReactionGroup[]) => {
		held = {
			...held,
			[subjectUri]: holdReactions(held[subjectUri] ?? {}, of(subjectUri), next)
		};
	};

	return { of, set };
};
