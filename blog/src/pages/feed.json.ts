// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { postHtml } from "../lib/feed";
import { getPosts, postAuthors, withBase } from "../lib/posts";

// json feed 1.1, as the go generator wrote it: the web app's timeline reads the
// posts tagged "announcement" and takes each one's slug from its url, so the
// urls keep their old shape, without the trailing slash
export const GET: APIRoute = async ({ site }) => {
	const base = new URL(withBase(""), site).href;
	const posts = await getPosts();
	const feed = {
		version: "https://jsonfeed.org/version/1.1",
		title: "The Tangled Blog",
		home_page_url: base,
		feed_url: `${base}/feed.json`,
		icon: `${base}/logos/dolly.png`,
		authors: [{ name: "Tangled" }],
		language: "en",
		items: await Promise.all(
			posts.map(async (post) => {
				const { slug, title, subtitle, image, ogImage, date, announce } =
					post.data;
				const url = `${base}/${slug}`;
				return {
					id: url,
					url,
					title,
					summary: subtitle || undefined,
					content_html: await postHtml(post, site!),
					image: ogImage ?? image,
					date_published: date.toISOString(),
					authors: postAuthors(post),
					tags: announce ? ["announcement"] : undefined,
				};
			}),
		),
	};
	return new Response(JSON.stringify(feed), {
		headers: { "content-type": "application/feed+json; charset=utf-8" },
	});
};
