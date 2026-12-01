import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import {
	createCob,
	eraseCob,
	updateCob,
	type CobRecord,
	type CobRef,
	type CobTarget
} from "#lib/api/cob.ts";
import { mentionsSupported } from "#lib/api/knot.ts";
import { filterBlobsFromMarkdown } from "#lib/api/markupBlobs.ts";
import type { MarkdownMention } from "#lib/api/markupMentions.ts";
import type { Blob } from "@atcute/lexicons/interfaces";
import { datetimeOf, nsidOf, type Did, type LabelKey } from "#lib/api/syntax.ts";
import type { TicketRecord, TicketState } from "#lib/api/records.ts";

// a pull is a ticket with a target branch
export const TICKET_COLLECTION = nsidOf("org.tangled.track.ticket");

export interface TicketProse {
	title: string;
	body: string;
	targetBranch?: string;
	tangledLabels?: readonly LabelKey[];
	blobs?: readonly Blob[];
	mentions?: MarkdownMention[];
}

const titleOf = (text: string): TicketRecord["title"] => ({
	$type: "org.tangled.markup.markdown#inline",
	text
});

// the knot refuses an empty markdown body, so leave a blank one out
const bodyOf = (
	text: string,
	blobs?: readonly Blob[],
	mentions?: MarkdownMention[],
	current?: TicketRecord["body"]
): TicketRecord["body"] =>
	text.trim()
		? {
				...current,
				$type: "org.tangled.markup.markdown",
				text,
				...(mentions ? { mentions: mentions.length ? mentions : undefined } : {}),
				blobs: filterBlobsFromMarkdown(current?.blobs, blobs, text)
			}
		: undefined;

const labelsOf = (keys: readonly LabelKey[]) =>
	keys.length
		? keys.map((key) => ({ $type: "org.tangled.label.defs#labelToken" as const, key }))
		: undefined;

export const createTicket = async (
	agent: OAuthUserAgent,
	target: CobTarget,
	repo: Did,
	{ title, body, blobs, mentions, targetBranch, tangledLabels }: TicketProse
): Promise<CobRecord<TicketRecord>> => {
	if (!(await mentionsSupported(target.knot))) mentions = undefined;
	const record: TicketRecord = {
		$type: "org.tangled.track.ticket",
		title: titleOf(title),
		body: bodyOf(body, blobs, mentions),
		state: "open",
		targetBranch,
		...(tangledLabels ? { tangledLabels: labelsOf(tangledLabels) } : {}),
		createdAt: datetimeOf(new Date().toISOString())
	};
	return { ...(await createCob(agent, target, repo, TICKET_COLLECTION, record)), value: record };
};

// a put replaces everything, so start from the stored record
export const editTicket = async (
	agent: OAuthUserAgent,
	target: CobTarget,
	from: CobRef,
	{ title, body, blobs, mentions, targetBranch, tangledLabels }: TicketProse
): Promise<CobRecord<TicketRecord>> => {
	if (!(await mentionsSupported(target.knot))) mentions = undefined;
	return updateCob<TicketRecord>(agent, target, from, (current) => ({
		...current,
		title: titleOf(title),
		body: bodyOf(body, blobs, mentions, current.body),
		targetBranch: targetBranch ?? current.targetBranch,
		...(tangledLabels ? { tangledLabels: labelsOf(tangledLabels) } : {})
	}));
};

export const setTicketState = (
	agent: OAuthUserAgent,
	target: CobTarget,
	from: CobRef,
	state: TicketState
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, target, from, (current) => ({ ...current, state }));

export const setTicketLabels = (
	agent: OAuthUserAgent,
	target: CobTarget,
	from: CobRef,
	keys: readonly LabelKey[]
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, target, from, (current) => ({
		...current,
		tangledLabels: labelsOf(keys)
	}));

export const setTicketAssignees = (
	agent: OAuthUserAgent,
	target: CobTarget,
	from: CobRef,
	assignees: readonly Did[]
): Promise<CobRecord<TicketRecord>> =>
	updateCob<TicketRecord>(agent, target, from, (current) => ({
		...current,
		assignees: assignees.length ? [...assignees] : undefined
	}));

export const eraseTicket = (
	agent: OAuthUserAgent,
	target: CobTarget,
	from: CobRef
): Promise<void> => eraseCob(agent, target, from);
