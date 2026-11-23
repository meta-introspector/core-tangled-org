// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { getPosts, withBase } from "../lib/posts";

const escape = (text: string): string =>
	text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const FEED_ID = "https://blog.tangled.org";

// atom, as the go generator wrote it, so existing subscriptions keep working
export const GET: APIRoute = async ({ site }) => {
	const base = new URL(withBase(""), site).href;
	const posts = await getPosts();
	const updated = (posts[0]?.data.date ?? new Date()).toISOString();

	const entries = posts.map(({ data }) => {
		const url = `${base}/${data.slug}`;
		const authors = data.authors.map((a) => a.name).join(" & ");
		return `  <entry>
    <title>${escape(data.title)}</title>
    <link href="${url}" rel="alternate"></link>
    <id>${FEED_ID}/${data.slug}</id>
    <published>${data.date.toISOString()}</published>
    <updated>${data.date.toISOString()}</updated>
    <summary type="html">${escape(data.subtitle)}</summary>
    <author><name>${escape(authors)}</name></author>
  </entry>`;
	});

	const body = `<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>The Tangled Blog</title>
  <id>${FEED_ID}/</id>
  <link href="${base}/"></link>
  <link href="${base}/feed.xml" rel="self"></link>
  <updated>${updated}</updated>
  <author><name>Tangled</name></author>
${entries.join("\n")}
</feed>
`;

	return new Response(body, { headers: { "content-type": "application/atom+xml; charset=utf-8" } });
};
