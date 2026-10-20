import { createBobbinClient } from "$lib/api/client";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { authorOf, target } from "$lib/api/enrich";
import { moderationTargets, subjectModeration } from "$lib/api/moderationLabels";
import { TICKET_COLLECTION } from "$lib/api/ticket";
import { EMPTY_COUNTS, trySearchTickets, type TicketSearchOutcome } from "$lib/api/ticketSearch";
import { settle, stream } from "$lib/api/load";
import { rkeyFromUri } from "$lib/api/uri";
import { labelsOfTokens, listLabelDefinitions } from "$lib/api/labels";
import type { IssueSummary } from "$lib/components/repo/types";
import { offsetFor, pageCount, pageParam } from "$lib/pagination";
import { queryFromUrl } from "$lib/ticketQuery";
import type { PageServerLoad } from "./$types";

const ISSUE_LIMIT = 30;
const AUTHOR_TARGETS = ["hits[].value.x-tngl-editor", "hits[].uri"];

export const load: PageServerLoad = async (event) => {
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
