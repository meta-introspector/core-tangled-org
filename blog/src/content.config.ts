import { defineCollection, z } from "astro:content";
import { glob } from "astro/loaders";

// the posts stay in blog/posts: the appview embeds the same files
// (blog.PostsFS) for the announcements on its home page
const posts = defineCollection({
	loader: glob({ pattern: "*.md", base: "./posts" }),
	schema: z.object({
		slug: z.string(),
		title: z.string(),
		subtitle: z.string().default(""),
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
