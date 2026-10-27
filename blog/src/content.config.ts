import { defineCollection, z } from "astro:content";
import { glob } from "astro/loaders";

// the posts stay in blog/posts: the appview embeds the same files
// (blog.PostsFS) for the announcements on its home page, and `blog publish`
// (cmd/blog) mirrors them to the pds as standard.site documents
const posts = defineCollection({
	loader: glob({ pattern: "*.md", base: "./posts" }),
	schema: z.object({
		slug: z.string(),
		// the standard.site document's record key, a TID; `blog publish` requires
		// it on every published post
		rkey: z.string().optional(),
		title: z.string(),
		subtitle: z.string().default(""),
		// tagged "announcement" in feed.json, which the web app's timeline shows
		announce: z.boolean().default(false),
		date: z.coerce.date(),
		image: z.string().url().optional(),
		draft: z.boolean().default(false),
		authors: z
			.array(
				z.object({
					name: z.string(),
					email: z.string().optional(),
					handle: z.string(),
				}),
			)
			.min(1),
	}),
});

export const collections = { posts };
