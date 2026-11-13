import type { CommentThread } from "#lib/components/comment/comments.ts";

export interface EventPerson {
	did: string;
	handle?: string;
}

export type TicketEventChange =
	| { kind: "labeled"; added: string[]; removed: string[] }
	| { kind: "assigned" | "unassigned"; assignee: EventPerson }
	| { kind: "renamed"; from: string; to: string }
	| { kind: "closed" | "completed" | "reopened" }
	| { kind: "linked"; pull: { number: string; title: string; href: string } }
	| { kind: "referenced"; commit: { sha: string; href: string } };

export type TicketEvent = TicketEventChange & {
	id: string;
	actor: EventPerson;
	createdAt: string;
};

export type TimelineItem =
	| { kind: "comment"; id: string; createdAt: string; thread: CommentThread }
	| { kind: "event"; id: string; createdAt: string; event: TicketEvent };

export const timelineOf = (threads: CommentThread[], events: TicketEvent[]): TimelineItem[] =>
	[
		...threads.map((thread) => ({
			kind: "comment" as const,
			id: thread.self.uri,
			createdAt: thread.self.createdAt,
			thread
		})),
		...events.map((event) => ({
			kind: "event" as const,
			id: event.id,
			createdAt: event.createdAt,
			event
		}))
	].sort((a, b) => a.createdAt.localeCompare(b.createdAt));
