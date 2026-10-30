// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { postHtml } from "../lib/feed";
import { getPosts, postAuthors, postPath, withBase } from "../lib/posts";

const escape = (text: string): string =>
	text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const FEED_ID = "https://blog.tangled.org";

// atom, as the go generator wrote it, so existing subscriptions keep working
export const GET: APIRoute = async ({ site }) => {
	const base = new URL(withBase(""), site).href;
	const posts = await getPosts();
	const updated = (posts[0]?.data.date ?? new Date()).toISOString();

	const entries = await Promise.all(
		posts.map(async (post) => {
			const { slug, title, subtitle, date } = post.data;
			const authors = postAuthors(post).map(
				(author) =>
					`    <author><name>${escape(author.name)}</name><uri>${author.url}</uri></author>`,
			);
			return `  <entry>
    <title>${escape(title)}</title>
    <link href="${new URL(postPath(post), site).href}" rel="alternate" type="text/html"/>
    <id>${FEED_ID}/${slug}</id>
    <published>${date.toISOString()}</published>
    <updated>${date.toISOString()}</updated>
${authors.join("\n")}${subtitle ? `\n    <summary>${escape(subtitle)}</summary>` : ""}
    <content type="html">${escape(await postHtml(post, site!))}</content>
  </entry>`;
		}),
	);

	const body = `<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en">
  <title>The Tangled Blog</title>
  <subtitle>Announcements, engineering write-ups and newsletters from the team building Tangled, a code forge on the AT Protocol.</subtitle>
  <id>${FEED_ID}/</id>
  <link href="${base}/" rel="alternate" type="text/html"/>
  <link href="${base}/feed.xml" rel="self" type="application/atom+xml"/>
  <updated>${updated}</updated>
  <author><name>Tangled</name><uri>https://tangled.org</uri></author>
  <icon>${base}/logos/dolly.png</icon>
${entries.join("\n")}
</feed>
`;

	return new Response(body, {
		headers: { "content-type": "application/atom+xml; charset=utf-8" },
	});
};
