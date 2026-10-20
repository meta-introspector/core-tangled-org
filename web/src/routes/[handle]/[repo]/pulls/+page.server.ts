import { createBobbinClient } from "$lib/api/client";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, target } from "$lib/api/enrich";
import { EMPTY_COUNTS, trySearchTickets, type TicketSearchOutcome } from "$lib/api/ticketSearch";
import { settle, stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import { labelsOfTokens, listLabelDefinitions } from "$lib/api/labels";
import type { PullSummary } from "$lib/components/repo/types";
import { offsetFor, pageCount, pageParam } from "$lib/pagination";
import { queryFromUrl } from "$lib/ticketQuery";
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
					enrich: [
						target(TICKET_AUTHOR_DOCS, ["hits[].value.x-tngl-editor", "hits[].uri"])
					]
				})
			: { result: null }
	);

	const definitions = repo.then((r) =>
		r.repoDid ? listLabelDefinitions(ctx, r.repoDid).catch(() => []) : []
	);

	const pulls = Promise.all([search, repo, definitions]).then(([{ result }, r, defs]) =>
		(result?.output.hits ?? []).map((hit): PullSummary => {
			// TODO: get the OG author from x-tngl-editor field of OG record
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

	const counts = search.then(({ result }) => result?.output.stateCounts ?? EMPTY_COUNTS);

	return settle(
		{
			query,
			page,
			pageCount: stream(
				search.then(({ result }) => pageCount(result?.output.total ?? 0, PULL_LIMIT))
			),
			pulls: stream(pulls),
			queryError: stream(search.then(({ error }) => error ?? null)),
			labelNames: stream(definitions.then((defs) => defs.map((d) => d.value.name))),
			openCount: stream(counts.then((c) => c.open)),
			closedCount: stream(counts.then((c) => c.closed)),
			completedCount: stream(counts.then((c) => c.completed))
		},
		event
	);
};
