import { getContext, setContext } from "svelte";
import { isDid, isHandle, type Did } from "@atcute/lexicons/syntax";
import { INVALID_HANDLE } from "#lib/api/profileIdentifier.ts";
import type { MarkdownMention } from "#lib/markup/mentions.ts";

export interface MentionPerson {
	did: string;
	handle?: string;
}

const MENTION_PEOPLE = Symbol("mention-people");

interface MentionSources {
	known: () => MentionPerson[];
	resolve?: () => Promise<MentionPerson[]>;
}

export const setMentionPeople = (
	known: MentionSources["known"],
	resolve?: MentionSources["resolve"]
) => setContext<MentionSources>(MENTION_PEOPLE, { known, resolve });

export const getMentionPeople = () => getContext<MentionSources | undefined>(MENTION_PEOPLE);

export const mentionedPeople = (mentions: readonly MarkdownMention[] = []) =>
	mentions.flatMap((mention) =>
		mention.$type === "org.tangled.markup.markdown#mentionUser"
			? [{ did: mention.did, handle: mention.handle }]
			: []
	);

export interface FrequentMention extends MentionPerson {
	did: Did;
	handle: string;
	count: number;
}

const HISTORY_LIMIT = 50;
const historyKey = (did: string) => `tangled.mentionHistory.${did}`;

const isFrequentMention = (value: unknown): value is FrequentMention => {
	if (!value || typeof value !== "object") return false;
	const { did, handle, count } = value as Partial<FrequentMention>;
	return (
		typeof did === "string" &&
		isDid(did) &&
		typeof handle === "string" &&
		isHandle(handle) &&
		handle !== INVALID_HANDLE &&
		typeof count === "number" &&
		Number.isSafeInteger(count) &&
		count > 0
	);
};

const readHistory = (did: string): FrequentMention[] => {
	try {
		const stored: unknown = JSON.parse(localStorage.getItem(historyKey(did)) ?? "[]");
		return Array.isArray(stored)
			? stored.filter(isFrequentMention).slice(0, HISTORY_LIMIT)
			: [];
	} catch {
		return [];
	}
};

export const frequentMentions = (did: string | undefined) =>
	did ? readHistory(did).sort((a, b) => b.count - a.count) : [];

export const rememberMentions = (author: string, mentions: readonly MarkdownMention[]) => {
	const people = new Map(
		mentionedPeople(mentions)
			.filter(({ did, handle }) => did !== author && handle !== INVALID_HANDLE)
			.map((person) => [person.did, person])
	);
	if (!people.size) return;
	const history = readHistory(author);
	const counts = new Map(history.map(({ did, count }) => [did, count]));
	const updated = [...people.values()].map((person) => ({
		...person,
		count: (counts.get(person.did) ?? 0) + 1
	}));
	const recent = [...updated, ...history.filter(({ did }) => !people.has(did))].slice(
		0,
		HISTORY_LIMIT
	);
	try {
		localStorage.setItem(historyKey(author), JSON.stringify(recent));
	} catch {
		// Storage can be unavailable in private browsing.
	}
};
