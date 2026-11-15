// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { byline, formatDate, getPosts, withBase } from "../lib/posts";

// the llmstxt.org index: what the blog is, then every post, linked as markdown
export const GET: APIRoute = async ({ site }) => {
	const posts = await getPosts();
	const lines = posts.map((post) => {
		const url = new URL(withBase(`/${post.data.slug}.md`), site).href;
		const about = [post.data.subtitle, `${byline(post)}, ${formatDate(post.data.date)}`].filter(Boolean).join(" · ");
		return `- [${post.data.title}](${url}): ${about}`;
	});

	const body = `# The Tangled Blog

> Announcements, engineering write-ups and newsletters from Tangled, a code forge built on the AT Protocol.

Every post is available as markdown at the same path with \`.md\` appended. All of them in one file: ${new URL(withBase("/llms-full.txt"), site).href}

## Posts

${lines.join("\n")}

## Optional

- [Tangled documentation](https://docs.tangled.org/llms.txt): how to use, self-host and build on Tangled
- [Tangled](https://tangled.org/llms.txt): the forge itself
`;

	return new Response(body, { headers: { "content-type": "text/plain; charset=utf-8" } });
};
