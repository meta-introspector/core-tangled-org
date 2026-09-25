import type * as ShTangledActorDefs from "$lib/api/lexicons/types/sh/tangled/actor/defs";
import type * as ShTangledFeedGetTimeline from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";

type TimelineItem = ShTangledFeedGetTimeline.$output["feed"][number];

export interface TimelineEvent<E> {
	event: E;
	eventAt: string;
}

interface Group<K extends string, E> {
	kind: K;
	key: string;
	actor: ShTangledActorDefs.ProfileViewBasic;
	items: TimelineEvent<E>[];
}

export type TimelineEntry =
	| Group<"follow", ShTangledFeedGetTimeline.FollowEvent>
	| Group<"star", ShTangledFeedGetTimeline.StarEvent>
	| Group<"create" | "fork", ShTangledFeedGetTimeline.RepoEvent>;

const GROUP_WINDOW_MS = 60 * 60 * 1000;

const withinWindow = (a: string, b: string) =>
	Math.abs(Date.parse(a) - Date.parse(b)) < GROUP_WINDOW_MS;

const toEntry = ({ event, eventAt }: TimelineItem): TimelineEntry | undefined => {
	switch (event.$type) {
		case "sh.tangled.feed.getTimeline#followEvent":
			return {
				kind: "follow",
				key: event.uri,
				actor: event.actor,
				items: [{ event, eventAt }]
			};
		case "sh.tangled.feed.getTimeline#starEvent":
			return {
				kind: "star",
				key: event.uri,
				actor: event.actor,
				items: [{ event, eventAt }]
			};
		case "sh.tangled.feed.getTimeline#repoEvent":
			return {
				kind: event.source ? "fork" : "create",
				key: event.uri,
				actor: event.repo.owner,
				items: [{ event, eventAt }]
			};
	}
};

export const groupTimeline = (feed: TimelineItem[]): TimelineEntry[] => {
	const entries: TimelineEntry[] = [];
	const open = new Map<string, { entry: TimelineEntry; lastIndex: number }>();
	let runActor: string | undefined;
	let runStart = 0;
	for (const [index, item] of feed.entries()) {
		const next = toEntry(item);
		if (!next) continue;
		if (next.actor.did !== runActor) {
			runActor = next.actor.did;
			runStart = index;
		}
		const groupKey = `${next.actor.did} ${next.kind}`;
		const group = open.get(groupKey);
		if (
			group &&
			(group.lastIndex >= runStart ||
				withinWindow(group.entry.items.at(-1)!.eventAt, item.eventAt))
		) {
			(group.entry.items as unknown[]).push(...next.items);
			group.lastIndex = index;
		} else {
			entries.push(next);
			open.set(groupKey, { entry: next, lastIndex: index });
		}
	}
	return entries;
};
