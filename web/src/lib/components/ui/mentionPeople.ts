import { getContext, setContext } from "svelte";

export interface MentionPerson {
	did: string;
	handle?: string;
}

const MENTION_PEOPLE = Symbol("mention-people");

export const setMentionPeople = (people: () => MentionPerson[]) =>
	setContext(MENTION_PEOPLE, people);

export const getMentionPeople = () =>
	getContext<(() => MentionPerson[]) | undefined>(MENTION_PEOPLE);
