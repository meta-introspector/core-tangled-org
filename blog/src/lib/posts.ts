import { existsSync } from "node:fs";
import { getCollection, type CollectionEntry } from "astro:content";

export type Post = CollectionEntry<"posts">;

// drafts show up in `astro dev` and nowhere else
export const getPosts = async (): Promise<Post[]> => {
	const posts = await getCollection("posts", (post) => import.meta.env.DEV || !post.data.draft);
	return posts.sort((a, b) => b.data.date.getTime() - a.data.date.getTime());
};

// "5 October 2026", set in capitals by .dateline
const dateFormat = new Intl.DateTimeFormat("en-GB", {
	year: "numeric",
	month: "long",
	day: "numeric",
	timeZone: "UTC",
});

export const formatDate = (date: Date): string => dateFormat.format(date);

export const profileUrl = (handle: string): string => `https://tangled.org/${handle}`;

// fetched once from bluesky's public api into public/avatars: the build is
// offline and tangled's avatar service needs signed urls
export const avatarSrc = (handle: string): string | undefined =>
	existsSync(`public/avatars/${handle}.jpg`) ? `/avatars/${handle}.jpg` : undefined;
