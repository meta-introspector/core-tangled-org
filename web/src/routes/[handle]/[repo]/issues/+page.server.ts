import { createBobbinClient } from "#lib/api/client.ts";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { authorOf, target } from "#lib/api/enrich.ts";
import { moderationTargets, subjectModeration } from "#lib/api/moderationLabels.ts";
import { TICKET_COLLECTION } from "#lib/api/ticket.ts";
import { EMPTY_COUNTS, trySearchTickets, type TicketSearchOutcome } from "#lib/api/ticketSearch.ts";
import { settle, stream } from "#lib/api/load.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { labelsOfTokens, listLabelDefinitions } from "#lib/api/labels.ts";
import type { IssueSummary } from "#lib/components/repo/types.ts";
import { offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import { queryFromUrl } from "#lib/ticketQuery.ts";
import { LiveDependency } from "#lib/live/keys.ts";
import type { PageServerLoad } from "./$types";

const ISSUE_LIMIT = 30;
const AUTHOR_TARGETS = ["hits[].author", "hits[].uri"];

export const load: PageServerLoad = async (event) => {
	event.depends(LiveDependency.tickets, LiveDependency.comments);
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const query = queryFromUrl(event.url);
	const page = pageParam(event.url);
	const offset = offsetFor(page, ISSUE_LIMIT);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const search = repo.then((r): Promise<TicketSearchOutcome> | TicketSearchOutcome =>
		r.repoDid
			? trySearchTickets(ctx, {
					repoDid: r.repoDid,
					kind: "issue",
					query,
					limit: ISSUE_LIMIT,
					offset,
					enrich: [
						target(TICKET_AUTHOR_DOCS, AUTHOR_TARGETS),
						...moderationTargets(TICKET_COLLECTION, {
							records: ["hits[].uri"],
							authors: AUTHOR_TARGETS
						})
					]
				})
			: { result: null }
	);

	const definitions = repo.then((r) =>
		r.repoDid ? listLabelDefinitions(ctx, r.repoDid).catch(() => []) : []
	);

	const issues = Promise.all([search, repo, definitions]).then(([{ result }, r, defs]) =>
		(result?.output.hits ?? []).map((hit): IssueSummary => {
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
					`/${r.ownerHandle}/${r.name}/issues`
				),
				moderation: subjectModeration(result!.data, TICKET_COLLECTION, {
					uri: hit.uri,
					author: author.did
				})
			};
		})
	);

	const counts = search.then(({ result }) => result?.output.stateCounts ?? EMPTY_COUNTS);

	return settle(
		{
			query,
			page,
			pageCount: stream(
				search.then(({ result }) => pageCount(result?.output.total ?? 0, ISSUE_LIMIT))
			),
			issues: stream(issues),
			queryError: stream(search.then(({ error }) => error ?? null)),
			labelNames: stream(definitions.then((defs) => defs.map((d) => d.value.name))),
			openCount: stream(counts.then((c) => c.open)),
			closedCount: stream(counts.then((c) => c.closed))
		},
		event
	);
};
