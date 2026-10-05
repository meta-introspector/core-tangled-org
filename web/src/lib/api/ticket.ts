import type { CanonicalResourceUri, Did, Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createCob, eraseCob, updateCob, type CobRecord, type CobRef } from "$lib/api/cob";
import type { TicketRecord, TicketState } from "$lib/api/records";

// a pull is a ticket with a target branch
const TICKET_COLLECTION = "org.tangled.track.ticket" as Nsid;

export interface TicketProse {
	title: string;
	body: string;
}

const titleOf = (text: string): TicketRecord["title"] => ({
	$type: "org.tangled.markup.markdown#inline",
	text
});

// the knot refuses an empty markdown body, so leave a blank one out
const bodyOf = (text: string, current?: TicketRecord["body"]): TicketRecord["body"] =>
	text.trim() ? { ...current, $type: "org.tangled.markup.markdown", text } : undefined;

export const createTicket = async (
	agent: OAuthUserAgent,
	knot: URL,
	repo: Did,
	{ title, body }: TicketProse,
	targetBranch?: string
): Promise<CobRecord<TicketRecord>> => {
	const record: TicketRecord = {
		$type: "org.tangled.track.ticket",
		title: titleOf(title),
		body: bodyOf(body),
		state: "open",
		targetBranch,
		createdAt: new Date().toISOString()
	};
	return { ...(await createCob(agent, knot, repo, TICKET_COLLECTION, record)), value: record };
};

// a put replaces everything, so start from the stored record
export const editTicket = (
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	{ title, body, targetBranch }: TicketProse & { targetBranch?: string }
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, knot, uri, (current) => ({
		...current,
		title: titleOf(title),
		body: bodyOf(body, current.body),
		targetBranch: targetBranch ?? current.targetBranch
	}));

export const setTicketState = (
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	state: Exclude<TicketState, "completed">
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, knot, uri, (current) => ({ ...current, state }));

export const setTicketLabels = (
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	keys: readonly string[]
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, knot, uri, (current) => ({
		...current,
		tangledLabels: keys.length
			? keys.map((key) => ({ $type: "org.tangled.label.defs#labelToken", key }))
			: undefined
	}));

export const eraseTicket = (agent: OAuthUserAgent, knot: URL, from: CobRef): Promise<void> =>
	eraseCob(agent, knot, from);
