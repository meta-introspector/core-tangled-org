import type { BobbinContext } from "$lib/api/client";
import type { Did } from "@atcute/lexicons/syntax";
import {
	enrich,
	countOf,
	handleOf,
	viewerUriOf,
	TYPE_COUNT,
	TYPE_VIEWER,
	TYPE_MINIDOC,
	type Enriched,
	type Sidecar,
	type LinkDescriptor,
	type LinkSource
} from "$lib/api/enrich";
import { fetchPage } from "$lib/api/pagination";
import { IdentityCache, INVALID_HANDLE, type MiniDoc } from "$lib/api/identity";
import {
	getProfile,
	getProfiles,
	type RecordView,
	type RepoRecord,
	type ProfileRecord
} from "$lib/api/records";
import { getViewerVouch } from "$lib/api/graph";
import type { SearchPage } from "$lib/api/search";
import { didFromUri, rkeyFromUri } from "$lib/api/uri";
import type { VouchRecord } from "$lib/api/graph";
import type * as ShTangledFeedStar from "$lib/api/lexicons/types/sh/tangled/feed/star";
import type * as ShTangledString from "$lib/api/lexicons/types/sh/tangled/string";
import type * as ShTangledGraphFollow from "$lib/api/lexicons/types/sh/tangled/graph/follow";
import type {
	RepoCardData,
	StringCardData,
	PersonData,
	VouchData,
	StarData,
	ProfileCardData,
	DirectVouch
} from "./types";
import { repoKey } from "./types";

export const PROFILE_PAGE_LIMIT = 30;

export interface ListPage<T> {
	items: T[];
	cursor?: string;
}

interface ListItem<V> {
	uri: string;
	value: V;
}

type RepoListItem = ListItem<RepoRecord>;

const EMPTY_SIDECAR: Sidecar = {};
const NO_REPO_ITEMS: RepoListItem[] = [];
const EMPTY_REPO_PAGE: Enriched<{ items: RepoListItem[] }> = {
	output: { items: NO_REPO_ITEMS },
	data: EMPTY_SIDECAR
};

type RecordPage<V> = {
	items: RecordView<V>[];
	cursor?: string;
};

const STAR_COUNT: LinkDescriptor = { source: "sh.tangled.feed.star:subject", type: TYPE_COUNT };
const STAR_VIEWER: LinkDescriptor = { source: "sh.tangled.feed.star:subject", type: TYPE_VIEWER };
const FOLLOW_STATS: LinkDescriptor[] = [
	{ source: "sh.tangled.graph.follow:subject", type: TYPE_COUNT },
	{ source: "sh.tangled.graph.follow:.repo", type: TYPE_COUNT }
];
const FOLLOW_VIEWER: LinkDescriptor = {
	source: "sh.tangled.graph.follow:subject",
	type: TYPE_VIEWER
};
const FOLLOWER_DOCS: LinkDescriptor = {
	source: "sh.tangled.graph.follow:.repo",
	type: TYPE_MINIDOC
};
const FOLLOWING_DOCS: LinkDescriptor = {
	source: "sh.tangled.graph.follow:subject",
	type: TYPE_MINIDOC
};
const REPO_OWNER_DOCS: LinkDescriptor = { source: "sh.tangled.repo:.repo", type: TYPE_MINIDOC };
const STAR_SUBJECT_DOCS: LinkDescriptor = {
	source: "sh.tangled.feed.star:subject",
	type: TYPE_MINIDOC
};

const starDescriptors = (viewerDid: string | undefined) =>
	viewerDid ? [STAR_COUNT, STAR_VIEWER] : [STAR_COUNT];

const target = (
	descriptor: LinkDescriptor,
	targets: NonNullable<LinkDescriptor["targets"]>
): LinkDescriptor => ({ ...descriptor, targets });

const targetAll = (
	descriptors: LinkDescriptor[],
	targets: NonNullable<LinkDescriptor["targets"]>
): LinkDescriptor[] => descriptors.map((descriptor) => target(descriptor, targets));

const toRepoCard = (item: RepoListItem, ownerHandle: string): RepoCardData => {
	const value = item.value;
	return {
		rkey: rkeyFromUri(item.uri),
		name: value.name ?? rkeyFromUri(item.uri),
		repoDid: value.repoDid ?? "",
		ownerHandle,
		description: value.description,
		knot: value.knot,
		createdAt: value.createdAt
	};
};

const resolveRepoCard = (item: RepoListItem, ownerHandle: string, data: Sidecar): RepoCardData => {
	const repo = toRepoCard(item, ownerHandle);
	if (!repo.repoDid) return { ...repo, stars: 0, viewerStarRkey: null };
	const stars = countOf(data, repo.repoDid, STAR_COUNT.source);
	const viewerUri = viewerUriOf(data, repo.repoDid, STAR_VIEWER.source);
	return { ...repo, stars, viewerStarRkey: viewerUri ? rkeyFromUri(viewerUri) : viewerUri };
};

const toStringCard = (
	item: ListItem<ShTangledString.Main>,
	ownerHandle: string
): StringCardData => {
	const value = item.value;
	return {
		rkey: rkeyFromUri(item.uri),
		ownerHandle,
		filename: value.filename,
		description: value.description,
		createdAt: value.createdAt,
		lines: value.contents?.split("\n").length ?? 1
	};
};

const resolvePeople = (
	dids: string[],
	data: Sidecar,
	docSource: LinkSource,
	viewerDid?: string,
	profiles?: Map<string, ProfileRecord>
): PersonData[] => {
	return [...new Set(dids)].map((did) => {
		const handle = handleOf(data, did, docSource);
		const followers = countOf(data, did, "sh.tangled.graph.follow:subject");
		const following = countOf(data, did, "sh.tangled.graph.follow:.repo");
		const isSelf = viewerDid === did;
		const viewerUri = viewerUriOf(data, did, FOLLOW_VIEWER.source);
		const viewerFollowRkey = viewerUri ? rkeyFromUri(viewerUri) : viewerUri;
		const profile = profiles?.get(did);
		return {
			did,
			handle,
			description: profile?.description,
			pronouns: profile?.pronouns,
			followers,
			following,
			isSelf,
			viewerFollowRkey
		};
	});
};

const resolveVouches = async (
	items: ListItem<VouchRecord>[],
	profileDid: string,
	cache: IdentityCache
): Promise<VouchData[]> => {
	return Promise.all(
		items.map(async (item): Promise<VouchData> => {
			const value = item.value;
			// the record's author is the voucher. If the author is the profile itself, the vouch
			// is outgoing. Otherwise, someone vouched for the profile.
			const direction = didFromUri(item.uri) === profileDid ? "outgoing" : "incoming";
			const otherDid =
				direction === "incoming" ? didFromUri(item.uri) : rkeyFromUri(item.uri);
			const handle =
				(await cache.resolve(otherDid).catch(() => null))?.handle ?? INVALID_HANDLE;
			return {
				uri: item.uri,
				did: otherDid,
				handle,
				kind: value.kind === "denounce" ? "denounce" : "vouch",
				direction,
				reason: value.reason,
				createdAt: value.createdAt
			};
		})
	);
};

const resolveStars = async (
	ctx: BobbinContext,
	starData: Sidecar,
	items: ListItem<ShTangledFeedStar.Main>[],
	viewerDid?: string
): Promise<StarData[]> => {
	const repoDids = [
		...new Set(
			items
				.map((item) => item.value.subject)
				.flatMap((s) => (s && "did" in s && s.did ? [s.did] : []))
		)
	];
	const enriched =
		repoDids.length > 0
			? await enrich<{ items: RepoListItem[] }>(ctx, {
					xrpc: "sh.tangled.repo.getReposByRepoDids",
					params: { dids: repoDids },
					enrich: [
						...targetAll(starDescriptors(viewerDid), ["items[].value.repoDid"]),
						target(REPO_OWNER_DOCS, ["items[].uri"])
					],
					viewer: viewerDid
				})
			: EMPTY_REPO_PAGE;
	const reposByDid = new Map(enriched.output.items.map((item) => [item.value.repoDid, item]));
	const resolved = items.map((item): StarData | null => {
		const value = item.value;
		const subject = value.subject;
		if (subject && "did" in subject && subject.did) {
			const repo = reposByDid.get(subject.did);
			if (!repo) return null;
			const ownerDid = didFromUri(repo.uri);
			const ownerHandle = handleOf(enriched.data, ownerDid, REPO_OWNER_DOCS.source);
			return {
				kind: "repo",
				uri: item.uri,
				createdAt: value.createdAt,
				repo: resolveRepoCard(repo, ownerHandle, enriched.data)
			};
		}
		if (subject && "uri" in subject && subject.uri) {
			const ownerDid = didFromUri(subject.uri);
			const ownerHandle = handleOf(starData, ownerDid, STAR_SUBJECT_DOCS.source);
			return {
				kind: "string",
				uri: item.uri,
				createdAt: value.createdAt,
				ownerHandle,
				rkey: rkeyFromUri(subject.uri)
			};
		}
		return null;
	});
	return resolved.filter((star): star is StarData => star !== null);
};

export interface ReposPageOptions {
	did: string;
	handle: string;
	viewerDid?: string;
	q?: string;
	offset?: number;
	limit?: number;
}

export const fetchReposPage = async (
	ctx: BobbinContext,
	{ did, handle, viewerDid, q, offset, limit = PROFILE_PAGE_LIMIT }: ReposPageOptions
): Promise<ListPage<RepoCardData>> => {
	const descriptors = starDescriptors(viewerDid);
	if (!q) {
		const enriched = await enrich<RecordPage<RepoRecord>>(ctx, {
			xrpc: "sh.tangled.repo.listRepos",
			params: { subject: did, limit, offset },
			enrich: targetAll(descriptors, ["items[].value.repoDid"]),
			viewer: viewerDid
		});
		const cards = new Map<string, RepoCardData>();
		for (const item of enriched.output.items) {
			const card = resolveRepoCard(item, handle, enriched.data);
			cards.set(repoKey(card), card);
		}
		return {
			items: Array.from(cards.values()),
			cursor: enriched.output.cursor
		};
	}
	const enriched = await enrich<SearchPage>(ctx, {
		xrpc: "sh.tangled.search.query",
		params: { q, nsid: "sh.tangled.repo", author: did, limit, offset },
		enrich: targetAll(descriptors, ["hits[].value.repoDid"]),
		viewer: viewerDid
	});
	// SAFETY: the query pins nsid to sh.tangled.repo, so every hit carries a repo record.
	// the search lexicon types a hit value as an open record because it serves every nsid.
	const hits = enriched.output.hits as RepoListItem[];
	return {
		items: hits.map((item) => resolveRepoCard(item, handle, enriched.data)),
		cursor: enriched.output.cursor ?? undefined
	};
};

export interface StringsPageOptions {
	did: string;
	handle: string;
	offset?: number;
	limit?: number;
}

export const fetchStringsPage = async (
	ctx: BobbinContext,
	{ did, handle, offset, limit = PROFILE_PAGE_LIMIT }: StringsPageOptions
): Promise<ListPage<StringCardData>> => {
	// SAFETY: did reaches this page loader from an already-resolved identity, so it is a
	// well-formed did. the lexicon params ask for the branded Did, which plain strings miss.
	const page = await fetchPage(ctx, "sh.tangled.string.listStrings", {
		subject: did as Did,
		limit,
		offset
	});
	// SAFETY: listStrings only returns sh.tangled.string records. its lexicon types the page
	// item value as an open record, so name the record type once here for the whole page.
	const items = page.items as ListItem<ShTangledString.Main>[];
	return { items: items.map((item) => toStringCard(item, handle)), cursor: page.cursor };
};

export interface StarredPageOptions {
	did: string;
	viewerDid?: string;
	offset?: number;
	limit?: number;
}

export const fetchStarredPage = async (
	ctx: BobbinContext,
	{ did, viewerDid, offset, limit = PROFILE_PAGE_LIMIT }: StarredPageOptions
): Promise<ListPage<StarData>> => {
	const page = await enrich<RecordPage<ShTangledFeedStar.Main>>(ctx, {
		xrpc: "sh.tangled.feed.listStarsBy",
		params: { subject: did, limit, offset },
		enrich: [target(STAR_SUBJECT_DOCS, ["items[].value.subject.uri"])]
	});
	return {
		items: await resolveStars(ctx, page.data, page.output.items, viewerDid),
		cursor: page.output.cursor
	};
};

export interface PeoplePageOptions {
	did: string;
	viewerDid?: string;
	direction: "followers" | "following";
	offset?: number;
	limit?: number;
}

export const fetchPeoplePage = async (
	ctx: BobbinContext,
	{ did, viewerDid, direction, offset, limit = PROFILE_PAGE_LIMIT }: PeoplePageOptions
): Promise<ListPage<PersonData>> => {
	const docs = direction === "followers" ? FOLLOWER_DOCS : FOLLOWING_DOCS;
	const targets = direction === "followers" ? ["items[].uri"] : ["items[].value.subject"];
	const enriched = await enrich<RecordPage<ShTangledGraphFollow.Main>>(ctx, {
		xrpc:
			direction === "followers"
				? "sh.tangled.graph.listFollows"
				: "sh.tangled.graph.listFollowsBy",
		params: { subject: did, limit, offset },
		enrich: targetAll(
			viewerDid ? [...FOLLOW_STATS, FOLLOW_VIEWER, docs] : [...FOLLOW_STATS, docs],
			targets
		),
		viewer: viewerDid
	});
	const dids =
		direction === "followers"
			? enriched.output.items.map((item) => didFromUri(item.uri))
			: enriched.output.items.map((item) => item.value.subject);
	// the enrich minidocs give handles, but not bio and pronouns. This code pulls the
	// profile records for this page's dids, and merges them in. getProfiles needs the
	// profile record at-uris, not bare dids.
	const uniqueDids = [...new Set(dids)];
	const profileUris = uniqueDids.map((d) => `at://${d}/sh.tangled.actor.profile/self`);
	const profiles =
		profileUris.length > 0
			? await getProfiles(ctx, profileUris)
					.then(
						(list) =>
							new Map(list.items.map((item) => [didFromUri(item.uri), item.value]))
					)
					.catch(() => new Map<string, ProfileRecord>())
			: new Map<string, ProfileRecord>();
	return {
		items: resolvePeople(dids, enriched.data, docs.source, viewerDid, profiles),
		cursor: enriched.output.cursor
	};
};

export interface VouchesPage {
	items: VouchData[];
}

export interface VouchesPageOptions {
	did: string;
	cache?: IdentityCache;
	limit?: number;
}

// listNetworkVouches returns incoming and outgoing vouches, interleaved in one list.
// Pagination is disabled for now, so this code fetches a single page.
export const fetchVouchesPage = async (
	ctx: BobbinContext,
	{ did, cache, limit = PROFILE_PAGE_LIMIT }: VouchesPageOptions
): Promise<VouchesPage> => {
	const identity = cache ?? new IdentityCache(ctx);
	// SAFETY: same as fetchStringsPage — did arrives already resolved, and the lexicon
	// params ask for the branded Did.
	const page = await fetchPage(ctx, "sh.tangled.graph.listNetworkVouches", {
		actor: did as Did,
		limit
	});
	// SAFETY: listNetworkVouches only returns sh.tangled.graph.vouch records. its lexicon
	// types the page item value as an open record, so name it once here.
	const vouches = page.items as ListItem<VouchRecord>[];
	const items = await resolveVouches(vouches, did, identity);
	return { items };
};

const FOLLOWERS_SOURCE: LinkSource = "sh.tangled.graph.follow:subject";
const FOLLOWING_SOURCE: LinkSource = "sh.tangled.graph.follow:.repo";

export interface ProfileCardOptions {
	// a did or handle. resolveMiniDoc accepts either.
	identifier: string;
	viewerDid?: string;
}

// the data behind the profile hovercard, fetched on demand when a card first opens. This
// aligns with the profile route load, but folds it into one resolveMiniDoc call (handle,
// follower and following counts, and the viewer's follow, in one round trip), plus the
// profile record for bio and pronouns. Network vouches are viewer-scoped and need the
// authenticated agent, so the caller fetches them separately.
export const fetchProfileCard = async (
	ctx: BobbinContext,
	{ identifier, viewerDid }: ProfileCardOptions
): Promise<ProfileCardData> => {
	const enriched = await enrich<MiniDoc>(ctx, {
		xrpc: "blue.microcosm.identity.resolveMiniDoc",
		params: { identifier },
		enrich: [
			{ source: FOLLOWERS_SOURCE, type: TYPE_COUNT, targets: ["did"] },
			{ source: FOLLOWING_SOURCE, type: TYPE_COUNT, targets: ["did"] },
			...(viewerDid
				? [{ source: FOLLOWERS_SOURCE, type: TYPE_VIEWER, targets: ["did"] }]
				: [])
		],
		viewer: viewerDid
	});
	const doc = enriched.output;
	const did = doc.did;
	const isSelf = viewerDid === did;

	const [profile, viewerVouch] = await Promise.all([
		getProfile(ctx, did)
			.then((view) => view.value)
			.catch(() => null),
		viewerDid && !isSelf
			? getViewerVouch(ctx, viewerDid, did)
					.then((v): DirectVouch | null =>
						v ? { kind: v.kind, reason: v.reason } : null
					)
					.catch(() => null)
			: Promise.resolve<DirectVouch | null>(null)
	]);

	const viewerFollowUri = isSelf ? null : viewerUriOf(enriched.data, did, FOLLOWERS_SOURCE);
	const viewerFollowRkey = viewerFollowUri ? rkeyFromUri(viewerFollowUri) : viewerFollowUri;

	return {
		did,
		handle: doc.handle,
		description: profile?.description,
		pronouns: profile?.pronouns,
		followers: countOf(enriched.data, did, FOLLOWERS_SOURCE),
		following: countOf(enriched.data, did, FOLLOWING_SOURCE),
		viewerFollowRkey,
		isSelf,
		viewerVouch
	};
};

export interface PinnedOptions {
	keys: readonly string[];
	handle: string;
	viewerDid?: string;
}

// pinned keys are repoDids or record uris. This code fetches them directly, and does not page
// through the owner's whole repo list. bobbin drops a record that it can no longer hydrate.
export const fetchPinned = async (
	ctx: BobbinContext,
	{ keys, handle, viewerDid }: PinnedOptions
): Promise<RepoCardData[]> => {
	const dids = keys.filter((key) => key.startsWith("did:"));
	const uris = keys.filter((key) => key.startsWith("at://"));
	const descriptors = starDescriptors(viewerDid);
	const [byDid, byUri] = await Promise.all([
		dids.length > 0
			? enrich<{ items: RepoListItem[] }>(ctx, {
					xrpc: "sh.tangled.repo.getReposByRepoDids",
					params: { dids },
					enrich: targetAll(descriptors, ["items[].value.repoDid"]),
					viewer: viewerDid
				})
			: EMPTY_REPO_PAGE,
		uris.length > 0
			? enrich<{ items: RepoListItem[] }>(ctx, {
					xrpc: "sh.tangled.repo.getRepos",
					params: { repos: uris },
					enrich: targetAll(descriptors, ["items[].value.repoDid"]),
					viewer: viewerDid
				})
			: EMPTY_REPO_PAGE
	]);
	const cards = new Map<string, RepoCardData>();
	for (const item of byDid.output.items) {
		const repoDid = item.value.repoDid;
		if (repoDid) cards.set(repoDid, resolveRepoCard(item, handle, byDid.data));
	}
	for (const item of byUri.output.items) {
		cards.set(item.uri, resolveRepoCard(item, handle, byUri.data));
	}
	return keys
		.map((key) => cards.get(key))
		.filter((card): card is RepoCardData => card !== undefined);
};
