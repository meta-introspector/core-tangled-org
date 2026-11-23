import { createBobbinClient } from "#lib/api/client.ts";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { authorOf, target } from "#lib/api/enrich.ts";
import { EMPTY_COUNTS, trySearchTickets, type TicketSearchOutcome } from "#lib/api/ticketSearch.ts";
import { settle, stream } from "#lib/api/load.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { labelsOfTokens, listLabelDefinitions } from "#lib/api/labels.ts";
import { latestPatch } from "#lib/api/records.ts";
import type { PullSummary } from "#lib/components/repo/types.ts";
import { offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import { queryFromUrl } from "#lib/ticketQuery.ts";
import type { PageServerLoad } from "./$types";

const PULL_LIMIT = 30;

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const query = queryFromUrl(event.url);
	const page = pageParam(event.url);
	const offset = offsetFor(page, PULL_LIMIT);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const search = repo.then((r): Promise<TicketSearchOutcome> | TicketSearchOutcome =>
		r.repoDid
			? trySearchTickets(ctx, {
					repoDid: r.repoDid,
					kind: "pull",
					query,
					limit: PULL_LIMIT,
					offset,
					enrich: [target(TICKET_AUTHOR_DOCS, ["hits[].author", "hits[].uri"])]
				})
			: { result: null }
	);

	const definitions = repo.then((r) =>
		r.repoDid ? listLabelDefinitions(ctx, r.repoDid).catch(() => []) : []
	);

	const pulls = Promise.all([search, repo, definitions]).then(([{ result }, r, defs]) =>
		(result?.output.hits ?? []).map((hit): PullSummary => {
			const author = authorOf(result!.data, hit, TICKET_AUTHOR_DOCS);
			return {
				uri: hit.uri,
				rkey: rkeyFromUri(hit.uri),
				title: hit.value.title.text,
				state: hit.state,
				authorDid: author.did,
				authorHandle: author.handle,
				createdAt: hit.value.createdAt,
				commentCount: hit.commentCount ?? 0,
				labels: labelsOfTokens(
					defs,
					r.repoDid ?? "",
					hit.value.tangledLabels,
					`/${r.ownerHandle}/${r.name}/pulls`
				)
			};
		})
	);

	const heads = Promise.all([search, repo]).then(async ([{ result }, r]) => {
		if (!r.spindle) return {};
		const entries = await Promise.all(
			(result?.output.hits ?? []).map(async (hit) => {
				const patch = await latestPatch(ctx, hit.uri).catch(() => undefined);
				return patch ? [[rkeyFromUri(hit.uri), patch.value.head.oid] as const] : [];
			})
		);
		return Object.fromEntries(entries.flat()) as Record<string, string>;
	});

	const counts = search.then(({ result }) => result?.output.stateCounts ?? EMPTY_COUNTS);

	return settle(
		{
			query,
			page,
			pageCount: stream(
				search.then(({ result }) => pageCount(result?.output.total ?? 0, PULL_LIMIT))
			),
			pulls: stream(pulls),
			heads: stream(heads),
			queryError: stream(search.then(({ error }) => error ?? null)),
			labelNames: stream(definitions.then((defs) => defs.map((d) => d.value.name))),
			openCount: stream(counts.then((c) => c.open)),
			closedCount: stream(counts.then((c) => c.closed)),
			completedCount: stream(counts.then((c) => c.completed))
		},
		event
	);
};
