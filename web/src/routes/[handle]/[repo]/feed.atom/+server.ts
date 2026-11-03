import { Feed, type Item } from "feed";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { authorOf, target } from "#lib/api/enrich.ts";
import { profileIdentifier } from "#lib/api/identity.ts";
import { log, tags } from "#lib/api/gitclient.ts";
import { searchTickets } from "#lib/api/ticketSearch.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

const PER_KIND = 100;
const MAX_ENTRIES = 100;
const KINDS = ["issues", "pulls", "commits", "tags"] as const;
type Kind = (typeof KINDS)[number];

const parseInclude = (raw: string | null): Set<Kind> => {
	if (!raw) return new Set(KINDS);
	const picked = raw.split(",").map((part) => {
		const kind = part.trim().toLowerCase();
		return kind === "prs" ? "pulls" : kind;
	});
	return new Set(KINDS.filter((kind) => picked.includes(kind)));
};

const TICKET_VERBS: Record<string, string> = {
	open: "opened",
	closed: "closed",
	completed: "merged"
};

const firstLine = (message: string): string => message.split("\n", 1)[0] || "(no message)";

export const GET: RequestHandler = async (event) => {
	const { ctx, git, doc } = await resolveRepoFromParams(event);
	const include = parseInclude(event.url.searchParams.get("include"));
	const slug = `${profileIdentifier(doc.handle, doc.did)}/${event.params.repo}`;
	const base = `${event.url.origin}/${slug}`;
	const signal = event.request.signal;

	const ticketEntries = async (kind: "issue" | "pull"): Promise<Item[]> => {
		const { output, data } = await searchTickets(
			ctx,
			{
				repoDid: git.repo,
				kind,
				query: "sort:created-desc",
				limit: PER_KIND,
				enrich: [target(TICKET_AUTHOR_DOCS, ["hits[].author", "hits[].uri"])]
			},
			{ signal }
		);
		const label = kind === "issue" ? "Issue" : "PR";
		const noun = kind === "issue" ? "issue" : "pull request";
		const path = kind === "issue" ? "issues" : "pulls";
		return output.hits.map((hit) => {
			const author = authorOf(data, hit, TICKET_AUTHOR_DOCS);
			const handle = profileIdentifier(author.handle, author.did);
			const title = hit.value.title.text;
			const verb = TICKET_VERBS[hit.state] ?? hit.state;
			return {
				title: `[${label}] ${title}`,
				content: `@${handle} ${verb} ${noun} "${title}" in ${slug}`,
				link: `${base}/${path}/${rkeyFromUri(hit.uri)}`,
				date: new Date(hit.value.createdAt),
				author: [{ name: handle }]
			};
		});
	};

	const commitEntries = async (): Promise<Item[]> => {
		const { commits } = await log(git, { ref: "HEAD", limit: PER_KIND });
		return commits.map((commit) => ({
			title: `[Commit ${commit.oid.slice(0, 7)}] ${firstLine(commit.message)}`,
			content: commit.message,
			link: `${base}/commit/${commit.oid}`,
			date: new Date(commit.author.when),
			author: [{ name: commit.author.name, email: commit.author.email }]
		}));
	};

	const tagEntries = async (): Promise<Item[]> => {
		const response = await tags(git, PER_KIND);
		return response.tags.flatMap((tag) => {
			const tagger = tag.annotation?.tagger;
			if (!tagger) return [];
			const name = tag.name.replace(/^refs\/tags\//, "");
			const message = tag.annotation?.message.trim();
			return [
				{
					title: `[Tag] ${name}`,
					content: message
						? `Tag ${name} created by ${tagger.name}:\n\n${message}`
						: `Tag ${name} created by ${tagger.name}`,
					link: `${base}/tags/${encodeURIComponent(name)}`,
					date: new Date(tagger.when),
					author: [{ name: tagger.name, email: tagger.email }]
				}
			];
		});
	};

	const sources: Record<Kind, () => Promise<Item[]>> = {
		issues: () => ticketEntries("issue"),
		pulls: () => ticketEntries("pull"),
		commits: commitEntries,
		tags: tagEntries
	};

	const items = (
		await Promise.all([...include].map((kind) => sources[kind]().catch((): Item[] => [])))
	)
		.flat()
		.filter((item) => !Number.isNaN(item.date.getTime()))
		.sort((a, b) => b.date.getTime() - a.date.getTime())
		.slice(0, MAX_ENTRIES);

	const feed = new Feed({
		title: `activity feed for @${slug}`,
		id: base,
		link: base,
		updated: items[0]?.date ?? new Date(0),
		generator: false
	});
	items.forEach((item) => feed.addItem(item));
	const body = feed.atom1();

	return new Response(body, {
		headers: { "content-type": "application/atom+xml; charset=utf-8" }
	});
};
