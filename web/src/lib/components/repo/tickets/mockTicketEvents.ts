import type {
	EventPerson,
	TicketEvent,
	TicketEventChange
} from "#lib/components/repo/tickets/ticketEvents.ts";

export interface MockTicket {
	uri: string;
	title: string;
	state: "open" | "closed" | "completed";
	createdAt: string;
	author: EventPerson;
	owner: EventPerson;
	assignee?: EventPerson;
	labelNames: string[];
	commentTimes: string[];
	repoPath: string;
	pull?: boolean;
}

interface Placed {
	gap: number;
	at: number;
	actor: EventPerson;
	change: TicketEventChange;
}

const shaOf = (seed: string) => {
	let hash = 0x811c9dc5;
	for (const char of seed) hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193);
	return (hash >>> 0).toString(16).padStart(8, "0").slice(0, 7);
};

export const mockTicketEvents = (ticket: MockTicket, now: Date = new Date()): TicketEvent[] => {
	const anchors = [ticket.createdAt, ...[...ticket.commentTimes].sort(), now.toISOString()].map(
		(time) => new Date(time).getTime()
	);
	const lastGap = anchors.length - 2;
	const gapAt = (gap: number) => Math.min(gap, lastGap);
	const { author, owner } = ticket;
	const sha = shaOf(ticket.uri);

	const placed: Placed[] = [
		{
			gap: 0,
			at: 0.2,
			actor: author,
			change: {
				kind: "labeled",
				added: ticket.labelNames.length ? ticket.labelNames : ["bug"],
				removed: []
			}
		},
		{
			gap: 0,
			at: 0.4,
			actor: owner,
			change: { kind: "assigned", assignee: ticket.assignee ?? owner }
		},
		{
			gap: gapAt(1),
			at: 0.5,
			actor: author,
			change: { kind: "renamed", from: `Draft: ${ticket.title}`, to: ticket.title }
		},
		{
			gap: lastGap,
			at: 0.4,
			actor: owner,
			change: {
				kind: "referenced",
				commit: { sha, href: `${ticket.repoPath}/commit/${sha}` }
			}
		}
	];

	if (!ticket.pull) {
		placed.push({
			gap: gapAt(2),
			at: 0.6,
			actor: owner,
			change: {
				kind: "linked",
				pull: {
					number: "1",
					title: `fix: ${ticket.title.toLowerCase()}`,
					href: `${ticket.repoPath}/pulls`
				}
			}
		});
	}

	if (ticket.state !== "open") {
		placed.push({ gap: lastGap, at: 0.8, actor: owner, change: { kind: ticket.state } });
	} else if (lastGap >= 3) {
		placed.push(
			{ gap: 1, at: 0.8, actor: owner, change: { kind: "closed" } },
			{ gap: 2, at: 0.3, actor: author, change: { kind: "reopened" } }
		);
	}

	return placed.map(({ gap, at, actor, change }, index) => ({
		...change,
		id: `mock-${index}`,
		actor,
		createdAt: new Date(anchors[gap] + (anchors[gap + 1] - anchors[gap]) * at).toISOString()
	}));
};
