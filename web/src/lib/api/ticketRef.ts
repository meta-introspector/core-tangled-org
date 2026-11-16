import type { Did } from "@atcute/lexicons/syntax";
import type { BobbinContext } from "#lib/api/client.ts";
import { COMMENT_COUNT } from "#lib/api/descriptors.ts";
import type { LineStat } from "#lib/api/diff.ts";
import { countOf, enrich, target } from "#lib/api/enrich.ts";
import { labelDefinitionUri, listLabelDefinitions } from "#lib/api/labels.ts";
import { listPatches, type TicketState, type TicketViewDetailed } from "#lib/api/records.ts";
import { loadDiffStat } from "#lib/api/repoDiff.ts";
import { summarize } from "#lib/markup/text.ts";
import type { Fetch } from "#lib/fetch.ts";

const EXCERPT_CHARS = 240;
const STAT_TIMEOUT_MS = 1_500;

export interface TicketRefView {
	isPull: boolean;
	state: TicketState;
	title: string;
	excerpt: string;
	author: { did: string; handle: string; avatarCid?: string };
	createdAt: string;
	labels: string[];
	commentCount: number;
	stat?: LineStat;
}

export const loadTicketRef = async (
	ctx: BobbinContext,
	repoDid: Did,
	rkey: string,
	config: Parameters<typeof loadDiffStat>[0],
	fetch: Fetch
): Promise<TicketRefView> => {
	const uri = `at://${repoDid}/org.tangled.track.ticket/${rkey}`;
	const [{ output: ticket, data }, definitions] = await Promise.all([
		enrich<TicketViewDetailed>(ctx, {
			xrpc: "org.tangled.track.getTicketView",
			params: { uri },
			enrich: [target(COMMENT_COUNT, ["uri"])]
		}),
		listLabelDefinitions(ctx, repoDid).catch(() => [])
	]);
	const isPull = ticket.targetBranch !== undefined;
	const names = new Map(definitions.map((definition) => [definition.uri, definition.value.name]));

	return {
		isPull,
		state: ticket.state,
		title: ticket.title.text,
		excerpt: summarize(ticket.body?.text ?? "", EXCERPT_CHARS),
		author: {
			did: ticket.author.did,
			handle: ticket.author.handle,
			avatarCid: ticket.author.avatarCid
		},
		createdAt: ticket.createdAt,
		labels: (ticket.tangledLabels ?? []).flatMap((token) => {
			const name = names.get(labelDefinitionUri(repoDid, token.key));
			return name ? [name] : [];
		}),
		commentCount: countOf(data, uri, COMMENT_COUNT),
		stat: isPull ? await latestStat(ctx, repoDid, uri, config, fetch) : undefined
	};
};

const latestStat = async (
	ctx: BobbinContext,
	repoDid: Did,
	uri: string,
	config: Parameters<typeof loadDiffStat>[0],
	fetch: Fetch
): Promise<LineStat | undefined> => {
	const patches = await listPatches(ctx, uri).catch(() => null);
	const latest = patches?.items.at(-1)?.value;
	if (!latest) return undefined;
	const stat = await loadDiffStat(
		config,
		repoDid,
		{ base: latest.base.oid, head: latest.head.oid, repo: latest.source?.repo },
		fetch,
		STAT_TIMEOUT_MS
	);
	return stat && { insertions: stat.insertions, deletions: stat.deletions };
};
