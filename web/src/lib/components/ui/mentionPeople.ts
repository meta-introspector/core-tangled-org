import { getContext, setContext } from "svelte";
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
