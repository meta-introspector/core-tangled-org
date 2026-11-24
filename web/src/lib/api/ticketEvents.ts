import type { BobbinContext } from "#lib/api/client.ts";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { enrich, handleOf, target } from "#lib/api/enrich.ts";
import { labelDefinitionUri, type SubjectLabels } from "#lib/api/labels.ts";
import type * as ListTicketEvents from "#lib/api/lexicons/types/org/tangled/temp/track/listTicketEvents.ts";
import type { TicketEvent, TicketEventChange } from "#lib/components/repo/tickets/ticketEvents.ts";

const LIST_TICKET_EVENTS = "org.tangled.temp.track.listTicketEvents";
const ASSIGNED = `${LIST_TICKET_EVENTS}#eventAssigned`;
const PEOPLE_TARGETS = [
	"events[].actor",
	`events[${ASSIGNED}].added[]`,
	`events[${ASSIGNED}].removed[]`
];

const STATE_CHANGE = { open: "reopened", closed: "closed", completed: "completed" } as const;

// first page only: a ticket edited more than 1000 times shows its latest 1000 changes
export const loadTicketEvents = async (
	ctx: BobbinContext,
	ticket: string,
	repoDid: string,
	labels: Promise<SubjectLabels>,
	viewer?: string
): Promise<TicketEvent[]> => {
	const [{ output, data }, { definitions }] = await Promise.all([
		enrich<ListTicketEvents.$output>(ctx, {
			xrpc: LIST_TICKET_EVENTS,
			params: { ticket, limit: 1000 },
			viewer,
			enrich: [target(TICKET_AUTHOR_DOCS, PEOPLE_TARGETS)]
		}),
		labels
	]);
	const person = (did: string) => ({ did, handle: handleOf(data, did, TICKET_AUTHOR_DOCS) });
	const names = new Map(definitions.map((definition) => [definition.uri, definition.value.name]));
	// a label whose definition is gone has no name to show
	const labelNames = (tokens: { key: string }[] = []) =>
		tokens.flatMap(({ key }) => names.get(labelDefinitionUri(repoDid, key)) ?? []);

	const changesOf = (event: ListTicketEvents.$output["events"][number]): TicketEventChange[] => {
		switch (event.$type) {
			case ASSIGNED:
				return [
					...(event.added ?? []).map((did) => ({
						kind: "assigned" as const,
						assignee: person(did)
					})),
					...(event.removed ?? []).map((did) => ({
						kind: "unassigned" as const,
						assignee: person(did)
					}))
				];
			case `${LIST_TICKET_EVENTS}#eventLabeled`: {
				const added = labelNames(event.added);
				const removed = labelNames(event.removed);
				return added.length || removed.length ? [{ kind: "labeled", added, removed }] : [];
			}
			case `${LIST_TICKET_EVENTS}#eventTitleChanged`:
				return [{ kind: "renamed", from: event.from.text, to: event.to.text }];
			case `${LIST_TICKET_EVENTS}#eventStateChanged`:
				return [{ kind: STATE_CHANGE[event.state] }];
			default:
				return [];
		}
	};

	return output.events.flatMap((event, index) =>
		changesOf(event).map((change, part) => ({
			...change,
			id: `${index}-${part}`,
			actor: person(event.actor),
			createdAt: event.createdAt
		}))
	);
};
