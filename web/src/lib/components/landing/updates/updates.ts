/*
 * Recent updates: what the Tangled team has been up to, as cards in four
 * kinds — a social post, a blog post, a changelog entry and an announcement.
 *
 * Live, they come from @tangled.org's Bluesky feed, as the old appview's home page did
 * (appview/bsky): posts become social cards, and a post linking to the blog becomes a blog
 * card. Changelog entries and announcements have no source yet.
 */

export const TANGLED_BSKY = "https://bsky.app/profile/tangled.org";
/** For a post whose author has no avatar set. */
const TANGLED_AVATAR = "/logos/dolly.svg";
const BLOG_HOST = "blog.tangled.org";

interface Image {
	src: string;
	alt: string;
}

/** A link card embedded in a post. */
interface Link {
	host: string;
	title: string;
	description?: string;
	thumb?: string;
}

interface Base {
	id: string;
	href: string;
	/** ISO date. Social cards show it relative (6w), the rest as a date (Jul 13, 2026). */
	at: string;
}

export interface SocialUpdate extends Base {
	kind: "social";
	name: string;
	handle: string;
	avatar: string;
	text: string;
	image?: Image;
	link?: Link;
	/** Likes, reposts, replies, in that order. */
	counts: [number, number, number];
}

export interface BlogUpdate extends Base {
	kind: "blog";
	title: string;
	summary?: string;
	image?: Image;
}

export interface ChangelogUpdate extends Base {
	kind: "changelog";
	text: string;
}

export interface AnnouncementUpdate extends Base {
	kind: "announcement";
	title: string;
	/** Paragraphs; `backticks` set a word in mono. */
	body: string[];
}

export type Update = SocialUpdate | BlogUpdate | ChangelogUpdate | AnnouncementUpdate;

export const KIND_LABEL: Record<Exclude<Update["kind"], "social">, string> = {
	blog: "Blog post",
	changelog: "Changelog",
	announcement: "Announcement"
};

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** 2h · 5d · 6w, then a date — Bluesky's short form. */
export function ago(at: string, now = Date.now()): string {
	const ms = Math.max(0, now - Date.parse(at));
	if (ms < HOUR) return `${Math.max(1, Math.floor(ms / 60_000))}m`;
	if (ms < DAY) return `${Math.floor(ms / HOUR)}h`;
	if (ms < 7 * DAY) return `${Math.floor(ms / DAY)}d`;
	if (ms < 10 * 7 * DAY) return `${Math.floor(ms / (7 * DAY))}w`;
	return date(at);
}

const DATE = new Intl.DateTimeFormat("en-US", {
	month: "short",
	day: "2-digit",
	year: "numeric",
	timeZone: "UTC"
});

/** Jul 13, 2026. */
export const date = (at: string) => DATE.format(new Date(at));

// ---- live: @tangled.org on Bluesky ----

/** The public AppView: no auth, CORS open, cached at the edge. */
const FEED_URL =
	"https://public.api.bsky.app/xrpc/app.bsky.feed.getAuthorFeed?actor=tangled.org&filter=posts_no_replies&limit=30";

/** How many updates the section shows. */
const LIVE_COUNT = 10;

// The slice of app.bsky.feed.getAuthorFeed this reads.
interface BskyImage {
	thumb: string;
	alt?: string;
}
interface BskyEmbed {
	$type: string;
	images?: BskyImage[];
	external?: { uri: string; title?: string; description?: string; thumb?: string };
	media?: BskyEmbed;
}
interface BskyPost {
	uri: string;
	author: { did: string; handle: string; displayName?: string; avatar?: string };
	record: { text?: string; createdAt?: string };
	embed?: BskyEmbed;
	likeCount?: number;
	repostCount?: number;
	replyCount?: number;
	indexedAt: string;
}
export interface BskyFeed {
	feed: { post: BskyPost }[];
}

const firstImage = (embed: BskyEmbed | undefined): Image | undefined => {
	if (embed?.media) return firstImage(embed.media);
	const img = embed?.images?.[0];
	return img ? { src: img.thumb, alt: img.alt ?? "" } : undefined;
};

const externalOf = (embed: BskyEmbed | undefined) => embed?.external ?? embed?.media?.external;

const linkCard = (external: BskyEmbed["external"]): Link | undefined => {
	if (!external) return undefined;
	let host: string;
	try {
		host = new URL(external.uri).host.replace(/^www\./, "");
	} catch {
		return undefined;
	}
	return {
		host,
		title: external.title?.trim() || host,
		description: external.description?.trim() || undefined,
		thumb: external.thumb
	};
};

const isBlog = (uri: string) => {
	try {
		return new URL(uri).host === BLOG_HOST;
	} catch {
		return false;
	}
};

/** One feed item as a card, or nothing for posts the section skips. */
function fromBsky(post: BskyPost): Update | undefined {
	const embed = post.embed;
	// A bare quote post reads as half a conversation out of context — the appview skipped
	// these too.
	if (embed?.$type === "app.bsky.embed.record#view") return undefined;

	const rkey = post.uri.split("/").pop() ?? "";
	const at = post.record.createdAt ?? post.indexedAt;
	const text = post.record.text?.trim() ?? "";
	const external = externalOf(embed);

	if (external && isBlog(external.uri)) {
		return {
			kind: "blog",
			id: post.uri,
			href: external.uri,
			at,
			title: external.title || text,
			summary: external.description || undefined,
			image: external.thumb ? { src: external.thumb, alt: "" } : undefined
		};
	}

	const image = firstImage(embed);
	const link = linkCard(external);
	if (!text && !image && !link) return undefined;
	return {
		kind: "social",
		id: post.uri,
		href: `https://bsky.app/profile/${post.author.handle}/post/${rkey}`,
		at,
		name: post.author.displayName?.trim() || post.author.handle,
		handle: post.author.handle,
		avatar: post.author.avatar ?? TANGLED_AVATAR,
		text,
		image,
		link,
		counts: [post.likeCount ?? 0, post.repostCount ?? 0, post.replyCount ?? 0]
	};
}

/** The feed as cards: newest first, a post the team also reposted shown once. */
export function fromBskyFeed(data: BskyFeed, count = LIVE_COUNT): Update[] {
	const seen = new Set<string>();
	const out: Update[] = [];
	for (const { post } of data.feed) {
		if (seen.has(post.uri)) continue;
		seen.add(post.uri);
		const update = fromBsky(post);
		if (update) out.push(update);
		if (out.length === count) break;
	}
	return out;
}

/** The live updates, or null when Bluesky can't be reached in time. */
export async function loadLiveUpdates(
	fetch: typeof globalThis.fetch,
	timeout = 2500
): Promise<Update[] | null> {
	try {
		const res = await fetch(FEED_URL, { signal: AbortSignal.timeout(timeout) });
		if (!res.ok) return null;
		return fromBskyFeed((await res.json()) as BskyFeed);
	} catch {
		return null;
	}
}
