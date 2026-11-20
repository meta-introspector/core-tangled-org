// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import { defineCollection, z } from "astro:content";
import { glob } from "astro/loaders";

// the posts stay in blog/posts: the appview embeds the same files
// (blog.PostsFS) for the announcements on its home page, and `blog publish`
// (cmd/blog) mirrors them to the pds as standard.site documents
const posts = defineCollection({
	// .mdx for posts that embed a component (a diagram, say)
	loader: glob({ pattern: "*.{md,mdx}", base: "./posts" }),
	schema: z.object({
		slug: z.string(),
		// the standard.site document's record key, a TID; `blog publish` requires
		// it on every published post
		rkey: z.string().optional(),
		title: z.string(),
		// a bare `subtitle:` in yaml is null: read it as none, as a wip post often has
		subtitle: z
			.string()
			.nullish()
			.transform((subtitle) => subtitle ?? ""),
		// tagged "announcement" in feed.json, which the web app's timeline shows
		announce: z.boolean().default(false),
		date: z.coerce.date(),
		image: z.string().url().optional(),
		// a raster stand-in for image where it can't be an svg, like link previews and feeds
		ogImage: z.string().url().optional(),
		video: z.string().url().optional(),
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
