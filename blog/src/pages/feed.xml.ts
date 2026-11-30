// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { postHtml } from "../lib/feed";
import { getPosts, postAuthors, postPath, withBase } from "../lib/posts";

const escape = (text: string): string =>
	text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const FEED_ID = "https://blog.tangled.org";

// atom, as the go generator wrote it, so existing subscriptions keep working.
// media:thumbnail (media rss, an extension atom allows) is where readers look for
// a post's image in their list views
export const GET: APIRoute = async ({ site, generator }) => {
	const base = new URL(withBase(""), site).href;
	const posts = await getPosts();
	const updated = (posts[0]?.data.date ?? new Date()).toISOString();

	const entries = await Promise.all(
		posts.map(async (post) => {
			const { slug, title, subtitle, date, image, ogImage } = post.data;
			const thumbnail = ogImage ?? image;
			const lines = [
				`<title>${escape(title)}</title>`,
				`<link href="${new URL(postPath(post), site).href}" rel="alternate" type="text/html"/>`,
				`<id>${FEED_ID}/${slug}</id>`,
				`<published>${date.toISOString()}</published>`,
				`<updated>${date.toISOString()}</updated>`,
				...postAuthors(post).map(
					(author) =>
						`<author><name>${escape(author.name)}</name><uri>${author.url}</uri></author>`,
				),
				subtitle && `<summary>${escape(subtitle)}</summary>`,
				thumbnail && `<media:thumbnail url="${escape(thumbnail)}"/>`,
				`<content type="html">${escape(await postHtml(post, site!))}</content>`,
			];
			return `  <entry>\n${lines
				.filter(Boolean)
				.map((line) => `    ${line}`)
				.join("\n")}\n  </entry>`;
		}),
	);

	const body = `<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/" xml:lang="en">
  <title>The Tangled Blog</title>
  <subtitle>Announcements, engineering write-ups and newsletters from the team building Tangled, a code forge on the AT Protocol.</subtitle>
  <id>${FEED_ID}/</id>
  <link href="${base}/" rel="alternate" type="text/html"/>
  <link href="${base}/feed.xml" rel="self" type="application/atom+xml"/>
  <updated>${updated}</updated>
  <author><name>Tangled</name><uri>https://tangled.org</uri></author>
  <icon>${base}/logos/dolly.png</icon>
  <generator uri="https://astro.build/" version="${escape(generator.replace(/^Astro v/, ""))}">Astro</generator>
${entries.join("\n")}
</feed>
`;

	return new Response(body, {
		headers: { "content-type": "application/atom+xml; charset=utf-8" },
	});
};
